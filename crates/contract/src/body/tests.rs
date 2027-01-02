use futures_executor::block_on;
use futures_util::stream;

use super::*;

#[test]
fn a_media_type_without_a_subtype_is_refused() {
    assert_eq!("text/".parse::<MediaType>(), Err(MediaTypeError));
}

fn body(chunks: Vec<Result<&'static [u8], &'static str>>) -> Body {
    let chunks = chunks
        .into_iter()
        .map(|chunk| chunk.map(Bytes::from_static).map_err(BodyError::new));
    Box::pin(stream::iter(chunks))
}

#[test]
fn a_body_is_collected_whole_whatever_size_it_was_said_to_have() {
    let collected = [
        (vec![], None),
        (vec![Ok(&b"glaze"[..])], Some(5)),
        (
            vec![Ok(&b"cone "[..]), Ok(&b"six, "[..]), Ok(&b"cone ten"[..])],
            Some(3),
        ),
    ]
    .map(|(chunks, size)| block_on(collect(body(chunks), size)).unwrap());
    assert_eq!(collected, ["", "glaze", "cone six, cone ten"]);
}

#[test]
fn a_body_that_stops_partway_is_not_taken_for_whole() {
    for chunks in [
        vec![Err("the disk is gone")],
        vec![Ok(&b"cone "[..]), Err("the disk is gone")],
        vec![Ok(&b"cone "[..]), Ok(&b"six"[..]), Err("the disk is gone")],
    ] {
        let error = block_on(collect(body(chunks), None)).unwrap_err();
        assert_eq!(error.to_string(), "the disk is gone");
    }
}
