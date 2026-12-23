use metis_gateway_contract::name::ShortName;
use metis_gateway_contract::slug::{MAX_SLUG_BYTES, Slug, SlugError, Slugger};

#[derive(Debug, Clone, Copy, Default)]
pub struct AsciiSlugger;

impl Slugger for AsciiSlugger {
    fn slug(&self, name: &ShortName) -> Result<Slug, SlugError> {
        let mut slug = slug::slugify(name.as_str());
        slug.truncate(MAX_SLUG_BYTES);
        slug.trim_end_matches('-').parse()
    }
}

#[cfg(test)]
mod tests;
