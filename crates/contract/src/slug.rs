use crate::checked::checked_string;
use crate::name::ShortName;

pub const MAX_SLUG_BYTES: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "a slug is lowercase letters, digits and single hyphens between them, at most {MAX_SLUG_BYTES}"
)]
pub struct SlugError;

fn check(value: String) -> Result<String, SlugError> {
    let plain = value.len() <= MAX_SLUG_BYTES
        && value.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        });
    if plain { Ok(value) } else { Err(SlugError) }
}

checked_string!(Slug, SlugError, check);

pub trait Slugger: Send + Sync {
    fn slug(&self, name: &ShortName) -> Result<Slug, SlugError>;
}

#[cfg(test)]
mod tests;
