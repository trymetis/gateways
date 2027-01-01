use utoipa_config::Config;

const ALIASES: &[[&str; 2]] = &[
    ["AccountId", "String"],
    ["AccountName", "String"],
    ["AccountTokenId", "String"],
    ["AccountTokenName", "String"],
    ["AttachmentId", "String"],
    ["Birthday", "String"],
    ["ClientDomain", "String"],
    ["ClientId", "String"],
    ["ClientName", "String"],
    ["Color", "String"],
    ["ContactId", "String"],
    ["Cursor", "String"],
    ["DateTimeValue", "String"],
    ["DisplayName", "String"],
    ["Domain", "String"],
    ["EmailAddress", "String"],
    ["EntryId", "String"],
    ["EntryName", "String"],
    ["EventId", "String"],
    ["GroupId", "String"],
    ["HeaderName", "String"],
    ["HeaderText", "String"],
    ["MediaType", "String"],
    ["MessageId", "String"],
    ["MessageIdHeader", "String"],
    ["Password", "String"],
    ["RecurrenceLine", "String"],
    ["RedirectUri", "String"],
    ["ShortName", "String"],
    ["Slug", "String"],
    ["SubscriptionId", "String"],
    ["SubscriptionUrl", "String"],
    ["ThreadId", "String"],
    ["TimeZoneName", "String"],
    ["UploadId", "String"],
    ["Limit", "u16"],
    ["LookupEmails", "Vec<String>"],
    ["MessageIds", "Vec<String>"],
];

pub fn write() {
    ALIASES
        .iter()
        .fold(Config::new(), |config, [name, alias]| {
            config.alias_for(name, alias)
        })
        .write_to_file();
}
