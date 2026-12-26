use super::*;

const PLACE: Place<'_> = Place {
    region: "eu-west-1",
    account: "210987654321",
    domain: "kilnworks.test",
    name: "metis-gateway-kilnworks-test",
    bucket: "metis-gateway-kilnworks-test-210987654321",
};

fn statements(policy: &str) -> Value {
    serde_json::from_str::<Value>(policy).unwrap()["Statement"].take()
}

#[test]
fn the_gateway_sends_only_from_its_own_domain() {
    let statements = statements(&PLACE.of_gateway());
    let sending = statements
        .as_array()
        .unwrap()
        .iter()
        .find(|statement| statement["Action"][0] == "ses:SendEmail")
        .unwrap();
    assert_eq!(
        sending,
        &json!({
            "Effect": "Allow",
            "Action": ["ses:SendEmail", "ses:SendRawEmail"],
            "Resource": [
                "arn:aws:ses:eu-west-1:210987654321:identity/kilnworks.test",
                "arn:aws:ses:eu-west-1:210987654321:identity/*@kilnworks.test",
                "arn:aws:ses:eu-west-1:210987654321:configuration-set/metis-gateway-kilnworks-test",
            ],
            "Condition": { "StringLike": { "ses:FromAddress": "*@kilnworks.test" } },
        })
    );
}

#[test]
fn only_the_gateways_own_rule_writes_mail_to_its_bucket() {
    assert_eq!(
        statements(&PLACE.of_bucket()),
        json!([{
            "Effect": "Allow",
            "Principal": { "Service": "ses.amazonaws.com" },
            "Action": "s3:PutObject",
            "Resource": "arn:aws:s3:::metis-gateway-kilnworks-test-210987654321/*",
            "Condition": {
                "StringEquals": { "AWS:SourceAccount": "210987654321" },
                "ArnLike": {
                    "AWS:SourceArn": "arn:aws:ses:eu-west-1:210987654321:receipt-rule-set/*:receipt-rule/metis-gateway-kilnworks-test"
                },
            },
        }])
    );
}
