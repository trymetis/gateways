use super::{folder, samples};

#[test]
fn every_committed_page_matches_its_template() {
    let stale: Vec<&str> = samples()
        .unwrap()
        .into_iter()
        .filter(|(name, html)| {
            std::fs::read_to_string(folder().join(name)).ok().as_ref() != Some(html)
        })
        .map(|(name, _)| name)
        .collect();
    assert_eq!(stale, Vec::<&str>::new());
}

#[test]
fn the_pages_folder_holds_only_the_samples() {
    let mut committed: Vec<String> = std::fs::read_dir(folder())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "html")
        })
        .map(|path| path.file_name().unwrap().to_str().unwrap().to_owned())
        .collect();
    committed.sort();
    let mut sampled: Vec<String> = samples()
        .unwrap()
        .into_iter()
        .map(|(name, _)| name.to_owned())
        .collect();
    sampled.sort();
    assert_eq!(committed, sampled);
}
