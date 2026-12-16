use super::*;

#[test]
fn a_domain_is_lowercased() {
    assert_eq!(
        "Mail.Quillfeather.ORG".parse::<Domain>().unwrap().as_str(),
        "mail.quillfeather.org"
    );
}

#[test]
fn a_single_label_is_not_a_domain() {
    assert_eq!(
        "localhost".parse::<Domain>(),
        Err(DomainError(email_address::Error::DomainTooFew))
    );
}

#[test]
fn an_address_keeps_its_local_part_and_lowercases_its_domain() {
    let address: EmailAddress = "Ana.Rivas+news@Quillfeather.ORG".parse().unwrap();
    assert_eq!(address.as_str(), "Ana.Rivas+news@quillfeather.org");
    assert_eq!(address.local(), "Ana.Rivas+news");
    assert_eq!(address.domain(), "quillfeather.org");
}

#[test]
fn an_address_with_a_quoted_local_part_is_kept() {
    let address: EmailAddress = "\"ana rivas@home\"@Quillfeather.org".parse().unwrap();
    assert_eq!(address.as_str(), "\"ana rivas@home\"@quillfeather.org");
    assert_eq!(address.local(), "\"ana rivas@home\"");
    assert_eq!(address.domain(), "quillfeather.org");
}

#[test]
fn an_address_with_a_display_name_is_refused() {
    assert_eq!(
        "Ana Rivas <ana@quillfeather.org>".parse::<EmailAddress>(),
        Err(EmailAddressError(
            email_address::Error::UnsupportedDisplayName
        ))
    );
}

#[test]
fn an_address_on_a_domain_literal_is_refused() {
    assert_eq!(
        "ana@[192.0.2.7]".parse::<EmailAddress>(),
        Err(EmailAddressError(
            email_address::Error::UnsupportedDomainLiteral
        ))
    );
}

#[test]
fn header_text_with_a_line_break_is_refused() {
    assert_eq!(
        "Quarterly\r\nBcc: x@y.org".parse::<HeaderText>(),
        Err(HeaderTextError::Control)
    );
}

#[test]
fn header_text_over_the_limit_is_refused() {
    assert_eq!(
        "h".repeat(MAX_HEADER_TEXT_BYTES + 1).parse::<HeaderText>(),
        Err(HeaderTextError::TooLong)
    );
}

#[test]
fn header_text_with_a_tab_is_kept() {
    assert_eq!(
        "Quarterly\tfigures".parse::<HeaderText>().map(String::from),
        Ok("Quarterly\tfigures".to_owned())
    );
}
