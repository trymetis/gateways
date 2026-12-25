use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{env, fs, io};

use proc_macro2::{Span, TokenStream as Tokens};
use quote::{format_ident, quote};
use syn::parse::{Parse, ParseStream, Parser};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Field, FieldValue, Fields, Ident, ItemStruct, LitStr, Token};

const ROOT: &str = "sql";
const MIGRATIONS: &str = "migrations";

fn refused(message: impl std::fmt::Display) -> syn::Error {
    syn::Error::new(Span::call_site(), message)
}

struct Block<'a> {
    marker: &'a str,
    sql: String,
}

fn blocks<'a>(path: &str, text: &'a str) -> syn::Result<Vec<Block<'a>>> {
    let mut blocks: Vec<Block<'a>> = Vec::new();
    for line in text.lines() {
        if let Some(marker) = line.strip_prefix("--") {
            blocks.push(Block {
                marker: marker.trim(),
                sql: String::new(),
            });
        } else if let Some(block) = blocks.last_mut() {
            block.sql.push_str(line);
            block.sql.push('\n');
        } else if !line.trim().is_empty() {
            return Err(refused(format!("{path} holds SQL above its first marker")));
        }
    }
    for block in &mut blocks {
        block.sql = block.sql.trim().to_owned();
        if block.sql.is_empty() {
            return Err(refused(format!(
                "{path} holds no SQL under `-- {}`",
                block.marker
            )));
        }
    }
    Ok(blocks)
}

fn ident(path: &str, name: &str) -> syn::Result<Ident> {
    syn::parse_str(name)
        .map_err(|_| refused(format!("{path} uses `{name}`, which is not a Rust name")))
}

struct Statement {
    name: Ident,
    sql: String,
}

fn statements(path: &str, text: &str) -> syn::Result<Vec<Statement>> {
    let mut statements: Vec<Statement> = Vec::new();
    for Block { marker, sql } in blocks(path, text)? {
        let name = marker.strip_prefix("name:").ok_or_else(|| {
            refused(format!(
                "{path} holds `-- {marker}`, where a statement starts with `-- name: …`"
            ))
        })?;
        let name = ident(path, name.trim())?;
        if statements.iter().any(|statement| statement.name == name) {
            return Err(refused(format!("{path} names `{name}` twice")));
        }
        statements.push(Statement { name, sql });
    }
    if statements.is_empty() {
        return Err(refused(format!("{path} holds no statement")));
    }
    Ok(statements)
}

struct Migration {
    component: Ident,
    statements: Vec<String>,
}

fn migration(path: &str, text: &str) -> syn::Result<Migration> {
    let blocks = blocks(path, text)?;
    let component = blocks
        .first()
        .and_then(|block| block.marker.strip_prefix("component:"))
        .ok_or_else(|| {
            refused(format!(
                "{path} does not start with `-- component: …`, which every migration names"
            ))
        })?;
    if let Some(block) = blocks[1..].iter().find(|block| !block.marker.is_empty()) {
        return Err(refused(format!(
            "{path} holds `-- {}`, where a lone `--` separates statements",
            block.marker
        )));
    }
    Ok(Migration {
        component: ident(path, component.trim())?,
        statements: blocks.into_iter().map(|block| block.sql).collect(),
    })
}

struct File {
    name: String,
    text: String,
}

struct Folder {
    path: String,
    components: BTreeMap<String, Vec<Statement>>,
    migrations: BTreeMap<String, Migration>,
}

impl Folder {
    fn parse(path: String, components: Vec<File>, migrations: Vec<File>) -> syn::Result<Self> {
        let components = components
            .into_iter()
            .map(|File { name, text }| {
                let statements = statements(&format!("{path}/{name}.sql"), &text)?;
                Ok((name, statements))
            })
            .collect::<syn::Result<_>>()?;
        let migrations = migrations
            .into_iter()
            .map(|File { name, text }| {
                let migration = migration(&format!("{path}/{MIGRATIONS}/{name}.sql"), &text)?;
                Ok((name, migration))
            })
            .collect::<syn::Result<_>>()?;
        Ok(Self {
            path,
            components,
            migrations,
        })
    }

    fn read(folder: &LitStr) -> syn::Result<Self> {
        let path = Path::new(ROOT).join(folder.value());
        let root = env::var_os("CARGO_MANIFEST_DIR")
            .map_or_default(PathBuf::from)
            .join(&path);
        let components = files(&root);
        let migrations = match files(&root.join(MIGRATIONS)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            read => read,
        };
        let unread = |error| {
            syn::Error::new(
                folder.span(),
                format!("{} cannot be read: {error}", path.display()),
            )
        };
        Self::parse(
            path.display().to_string(),
            components.map_err(unread)?,
            migrations.map_err(unread)?,
        )
    }

    fn overlaid(mut self, over: Self) -> Self {
        self.components.extend(over.components);
        self.migrations.extend(over.migrations);
        self
    }

    fn check_order(&self) -> syn::Result<()> {
        for (index, id) in self.migrations.keys().enumerate() {
            let named = id
                .strip_prefix(&format!("{index:04}_"))
                .is_some_and(|name| {
                    !name.is_empty()
                        && name
                            .bytes()
                            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_'))
                });
            if !named {
                return Err(refused(format!(
                    "the migration `{id}` is not `{index:04}_` and a name in lowercase letters, digits and underscores"
                )));
            }
        }
        Ok(())
    }

    fn check_covers(&self, other: &Self) -> syn::Result<()> {
        let (path, whole) = (&self.path, &other.path);
        for (component, statements) in &other.components {
            let Some(held) = self.components.get(component) else {
                return Err(refused(format!(
                    "{path} has no {component}.sql, which {whole} has"
                )));
            };
            let missing = statements
                .iter()
                .find(|statement| held.iter().all(|held| held.name != statement.name));
            if let Some(Statement { name, .. }) = missing {
                return Err(refused(format!(
                    "{path}/{component}.sql has no `{name}`, which {whole}/{component}.sql has"
                )));
            }
        }
        for id in other.migrations.keys() {
            if !self.migrations.contains_key(id) {
                return Err(refused(format!(
                    "{path}/{MIGRATIONS} has no {id}.sql, which {whole}/{MIGRATIONS} has"
                )));
            }
        }
        Ok(())
    }
}

fn files(folder: &Path) -> io::Result<Vec<File>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.extension().is_some_and(|extension| extension == "sql")
            && let Some(name) = path.file_stem()
        {
            files.push(File {
                name: name.to_string_lossy().into_owned(),
                text: fs::read_to_string(&path)?,
            });
        }
    }
    Ok(files)
}

fn component_type(component: &str) -> Ident {
    let name: String = component
        .split('_')
        .flat_map(|word| {
            let (first, rest) = word.split_at(word.len().min(1));
            [first.to_ascii_uppercase(), rest.to_owned()]
        })
        .collect();
    format_ident!("{name}Statements")
}

fn declared(folders: &[Folder], mut item: ItemStruct) -> syn::Result<Tokens> {
    let Some((first, others)) = folders.split_first() else {
        return Err(refused("`statement_fields` takes the folders to read"));
    };
    for other in others {
        other.check_covers(first)?;
        first.check_covers(other)?;
    }
    let span = item.span();
    let Fields::Named(fields) = &mut item.fields else {
        return Err(syn::Error::new(
            span,
            "`statement_fields` applies only to structs with named fields",
        ));
    };

    let mut types = Vec::new();
    for (component, statements) in &first.components {
        let field = ident(&first.path, component)?;
        let ty = component_type(component);
        let names = statements.iter().map(|statement| &statement.name);
        types.push(quote! {
            #[derive(Debug, Clone, Copy)]
            pub struct #ty {
                #(pub #names: &'static str),*
            }
        });
        fields
            .named
            .push(Field::parse_named.parse2(quote!(pub #field: #ty))?);
    }
    fields
        .named
        .push(Field::parse_named.parse2(quote!(pub migrations: &'static [Migration]))?);
    Ok(quote!(#(#types)* #item))
}

fn filled(dialect: &Folder, rest: &[FieldValue]) -> syn::Result<Tokens> {
    dialect.check_order()?;
    let components = dialect
        .components
        .iter()
        .map(|(component, statements)| {
            let field = ident(&dialect.path, component)?;
            let ty = component_type(component);
            let names = statements.iter().map(|statement| &statement.name);
            let texts = statements.iter().map(|statement| &statement.sql);
            Ok(quote!(#field: crate::statements::#ty { #(#names: #texts),* }))
        })
        .collect::<syn::Result<Vec<_>>>()?;
    let migrations = dialect.migrations.iter().map(|(id, migration)| {
        let Migration {
            component,
            statements,
        } = migration;
        quote!(crate::statements::Migration {
            id: #id,
            component: crate::migrate::Component::#component,
            statements: &[#(#statements),*],
        })
    });
    Ok(quote!(crate::statements::Statements {
        #(#components,)*
        migrations: &[#(#migrations),*],
        #(#rest),*
    }))
}

pub struct Folders(Vec<LitStr>);

impl Parse for Folders {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let folders = Punctuated::<LitStr, Token![,]>::parse_terminated(input)?;
        Ok(Self(folders.into_iter().collect()))
    }
}

pub fn expand_fields(folders: &Folders, item: ItemStruct) -> syn::Result<Tokens> {
    let folders = folders
        .0
        .iter()
        .map(Folder::read)
        .collect::<syn::Result<Vec<_>>>()?;
    declared(&folders, item)
}

pub struct Dialect {
    folders: Vec<LitStr>,
    rest: Vec<FieldValue>,
}

impl Parse for Dialect {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut folders = Vec::new();
        while input.peek(LitStr) {
            folders.push(input.parse()?);
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        let rest = Punctuated::<FieldValue, Token![,]>::parse_terminated(input)?;
        Ok(Self {
            folders,
            rest: rest.into_iter().collect(),
        })
    }
}

pub fn expand(dialect: &Dialect) -> syn::Result<Tokens> {
    let folder = dialect
        .folders
        .iter()
        .map(Folder::read)
        .reduce(|under, over| Ok(under?.overlaid(over?)))
        .ok_or_else(|| refused("`statements!` takes the folders to read"))??;
    filled(&folder, &dialect.rest)
}

#[cfg(test)]
mod tests;
