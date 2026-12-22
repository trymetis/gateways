use super::{BackendError, Chain};

#[derive(Debug, thiserror::Error)]
enum Layer {
    #[error("the kiln is cold")]
    Cold,
    #[error("the glaze did not set")]
    Unset(#[source] Box<Self>),
    #[error("the firing stopped")]
    Stopped(#[source] Box<Self>),
    #[error("the order is late: {0}")]
    Late(#[source] Box<Self>),
}

#[test]
fn every_cause_is_shown_from_the_outermost_in() {
    let error = Layer::Stopped(Box::new(Layer::Unset(Box::new(Layer::Cold))));
    assert_eq!(
        Chain(&BackendError::new(error)).to_string(),
        "the firing stopped: the glaze did not set: the kiln is cold"
    );
}

#[test]
fn a_cause_the_message_already_ends_with_is_shown_once() {
    let error = Layer::Late(Box::new(Layer::Unset(Box::new(Layer::Cold))));
    assert_eq!(
        Chain(&error).to_string(),
        "the order is late: the glaze did not set: the kiln is cold"
    );
}
