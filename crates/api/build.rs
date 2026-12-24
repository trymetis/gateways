use std::collections::BTreeSet;
use std::error::Error;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs, io};

use askama_parser::{Ast, Node, Syntax};
use oxc_allocator::Allocator;
use oxc_codegen::{Codegen, CodegenOptions, CommentOptions};
use oxc_mangler::MangleOptions;
use oxc_minifier::{CompressOptions, Minifier, MinifierOptions};
use oxc_parser::Source;

const CLASS: &str = "class=\"";

struct Page {
    templates: PathBuf,
    replaced: BTreeSet<String>,
    classes: BTreeSet<String>,
}

impl Page {
    fn read(&mut self, template: &str) -> Result<(), Box<dyn Error>> {
        let path = self.templates.join(template);
        let source = fs::read_to_string(&path)
            .map_err(|error| format!("{} cannot be read: {error}", path.display()))?;
        let ast = Ast::from_str(&source, Some(path.into()), &Syntax::default())
            .map_err(|error| error.to_string())?;
        let mut parent = None;
        self.walk(ast.nodes(), &mut parent)?;
        parent.map_or(Ok(()), |parent| self.read(&parent))
    }

    fn walk(
        &mut self,
        nodes: &[Box<Node<'_>>],
        parent: &mut Option<String>,
    ) -> Result<(), Box<dyn Error>> {
        for node in nodes {
            match &**node {
                Node::Lit(text) => self.take_classes(&text.val)?,
                Node::Extends(extends) => *parent = Some(extends.path.to_owned()),
                Node::Include(include) => self.read(include.path)?,
                Node::BlockDef(block) => {
                    if self.replaced.insert((*block.name).to_owned()) {
                        self.walk(&block.nodes, parent)?;
                    }
                }
                Node::If(condition) => {
                    for branch in &condition.branches {
                        self.walk(&branch.nodes, parent)?;
                    }
                }
                Node::Match(matched) => {
                    for arm in &matched.arms {
                        self.walk(&arm.nodes, parent)?;
                    }
                }
                Node::Loop(repeated) => {
                    self.walk(&repeated.body, parent)?;
                    self.walk(&repeated.else_nodes, parent)?;
                }
                Node::Import(_) | Node::Macro(_) | Node::FilterBlock(_) | Node::Raw(_) => {
                    return Err("a page template uses a tag its styles are not read from".into());
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn take_classes(&mut self, text: &str) -> Result<(), Box<dyn Error>> {
        for rest in text.split(CLASS).skip(1) {
            let (classes, _) = rest
                .split_once('"')
                .ok_or("a class attribute holds a template expression")?;
            self.classes
                .extend(classes.split_whitespace().map(str::to_owned));
        }
        Ok(())
    }
}

fn style(tailwind: &str, templates: &Path, out: &Path, name: &str) -> Result<(), Box<dyn Error>> {
    let mut page = Page {
        templates: templates.to_owned(),
        replaced: BTreeSet::new(),
        classes: BTreeSet::new(),
    };
    page.read(&format!("pages/{name}.html"))?;
    let classes = page.classes.into_iter().collect::<Vec<_>>().join(" ");
    let input = out.join(format!("{name}.input.css"));
    fs::write(
        &input,
        format!(
            "@import \"{}\";\n@source inline({classes:?});\n",
            templates.join("tailwind.css").display()
        ),
    )?;
    let run = Command::new(tailwind)
        .arg("--minify")
        .arg("--cwd")
        .arg(out)
        .arg("--input")
        .arg(&input)
        .arg("--output")
        .arg(out.join(format!("{name}.css")))
        .output()
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => {
                format!(
                    "{tailwind} is not on the PATH; install it with .github/scripts/tailwind.sh"
                )
            }
            _ => format!("{tailwind} did not run: {error}"),
        })?;
    if run.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{tailwind} could not write the style of {name}: {}",
            String::from_utf8_lossy(&run.stderr)
        )
        .into())
    }
}

fn page_names(folder: &Path) -> Result<BTreeSet<String>, Box<dyn Error>> {
    fs::read_dir(folder)?
        .map(|entry| {
            let path = entry?.path();
            path.file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_suffix(".html"))
                .map(str::to_owned)
                .ok_or_else(|| format!("{} is not a page", path.display()).into())
        })
        .collect()
}

fn minified(script: &Path) -> Result<String, Box<dyn Error>> {
    let allocator = Allocator::default();
    let parsed = Source::read_from_file(script, &allocator)?.parse();
    if let Some(problem) = parsed.diagnostics.first() {
        return Err(format!("{}: {problem}", script.display()).into());
    }
    let mut program = parsed.program;
    let result = Minifier::new(MinifierOptions {
        mangle: Some(MangleOptions::default()),
        mangle_properties: None,
        compress: Some(CompressOptions::smallest()),
    })
    .minify(&allocator, &mut program);
    let written = Codegen::new()
        .with_options(CodegenOptions {
            minify: true,
            comments: CommentOptions::disabled(),
            ..CodegenOptions::default()
        })
        .with_scoping(result.scoping)
        .build(&program);
    Ok(written.code)
}

fn main() -> Result<(), Box<dyn Error>> {
    metis_gateway_utoipa_config::write();
    println!("cargo::rerun-if-changed=templates");
    println!("cargo::rerun-if-changed=tailwind-version");
    let tailwind = format!("tailwindcss-{}", include_str!("tailwind-version").trim());
    let templates = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?).join("templates");
    let out = PathBuf::from(env::var("OUT_DIR")?);
    let mut styles = String::new();
    for name in page_names(&templates.join("pages"))? {
        style(&tailwind, &templates, &out, &name)?;
        writeln!(
            styles,
            "pub const {}: &str = include_str!(\"{name}.css\");",
            name.to_ascii_uppercase()
        )?;
    }
    fs::write(out.join("styles.rs"), styles)?;
    fs::write(out.join("page.js"), minified(&templates.join("page.js"))?)?;
    Ok(())
}
