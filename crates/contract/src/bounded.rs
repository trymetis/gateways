use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BoundedError {
    #[error("at least {min} items are needed")]
    TooFew { min: usize },
    #[error("at most {max} items are allowed")]
    TooMany { max: usize },
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Vec<T>")]
pub struct Bounded<T, const MIN: usize, const MAX: usize>(Vec<T>);

impl<T, const MIN: usize, const MAX: usize> Bounded<T, MIN, MAX> {
    #[must_use]
    pub fn as_slice(&self) -> &[T] {
        &self.0
    }

    #[must_use]
    pub fn into_vec(self) -> Vec<T> {
        self.0
    }
}

impl<T, const MIN: usize, const MAX: usize> TryFrom<Vec<T>> for Bounded<T, MIN, MAX> {
    type Error = BoundedError;

    fn try_from(items: Vec<T>) -> Result<Self, Self::Error> {
        if items.len() < MIN {
            return Err(BoundedError::TooFew { min: MIN });
        }
        if items.len() > MAX {
            return Err(BoundedError::TooMany { max: MAX });
        }
        Ok(Self(items))
    }
}

#[cfg(test)]
mod tests;
