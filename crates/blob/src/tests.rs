use super::*;

fn disposition(name: &str) -> String {
    let media_type = "application/pdf".parse().unwrap();
    Saved::new(&name.parse().unwrap(), media_type).disposition
}

#[test]
fn a_file_is_saved_under_its_own_name_whatever_letters_it_has() {
    assert_eq!(
        [
            disposition("Kiln plan.pdf"),
            disposition("Forno às 9h.pdf"),
            disposition("50% \"glaze\"; a\\b.pdf"),
        ],
        [
            "attachment; filename=\"Kiln plan.pdf\"; filename*=UTF-8''Kiln%20plan%2Epdf",
            "attachment; filename=\"Forno _s 9h.pdf\"; filename*=UTF-8''Forno%20%C3%A0s%209h%2Epdf",
            "attachment; filename=\"50_ _glaze_; a_b.pdf\"; \
             filename*=UTF-8''50%25%20%22glaze%22%3B%20a%5Cb%2Epdf",
        ]
    );
}
