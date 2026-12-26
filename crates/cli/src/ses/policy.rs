use serde_json::{Value, json};

#[derive(Debug, Clone, Copy)]
pub struct Place<'a> {
    pub region: &'a str,
    pub account: &'a str,
    pub domain: &'a str,
    pub name: &'a str,
    pub bucket: &'a str,
}

fn policy(statements: &Value) -> String {
    json!({ "Version": "2012-10-17", "Statement": statements }).to_string()
}

pub fn assumed_by_lambda() -> String {
    policy(&json!([{
        "Effect": "Allow",
        "Principal": { "Service": "lambda.amazonaws.com" },
        "Action": "sts:AssumeRole",
    }]))
}

impl Place<'_> {
    fn ses(&self, resource: &str) -> String {
        format!("arn:aws:ses:{}:{}:{resource}", self.region, self.account)
    }

    pub fn rule(&self, set: &str) -> String {
        self.ses(&format!(
            "receipt-rule-set/{set}:receipt-rule/{}",
            self.name
        ))
    }

    pub fn of_gateway(&self) -> String {
        let files = format!("arn:aws:s3:::{}", self.bucket);
        policy(&json!([
            {
                "Effect": "Allow",
                "Action": [
                    "s3:GetObject",
                    "s3:PutObject",
                    "s3:DeleteObject",
                    "s3:AbortMultipartUpload",
                    "s3:ListMultipartUploadParts",
                ],
                "Resource": format!("{files}/*"),
            },
            { "Effect": "Allow", "Action": "s3:ListBucket", "Resource": files },
            {
                "Effect": "Allow",
                "Action": ["ses:SendEmail", "ses:SendRawEmail"],
                "Resource": [
                    self.ses(&format!("identity/{}", self.domain)),
                    self.ses(&format!("identity/*@{}", self.domain)),
                    self.ses(&format!("configuration-set/{}", self.name)),
                ],
                "Condition": {
                    "StringLike": { "ses:FromAddress": format!("*@{}", self.domain) },
                },
            },
            {
                "Effect": "Allow",
                "Action": ["logs:CreateLogGroup", "logs:CreateLogStream", "logs:PutLogEvents"],
                "Resource": "*",
            },
        ]))
    }

    pub fn of_bucket(&self) -> String {
        policy(&json!([{
            "Effect": "Allow",
            "Principal": { "Service": "ses.amazonaws.com" },
            "Action": "s3:PutObject",
            "Resource": format!("arn:aws:s3:::{}/*", self.bucket),
            "Condition": {
                "StringEquals": { "AWS:SourceAccount": self.account },
                "ArnLike": { "AWS:SourceArn": self.rule("*") },
            },
        }]))
    }

    pub fn of_topic(&self, topic: &str) -> String {
        policy(&json!([{
            "Effect": "Allow",
            "Principal": { "Service": "ses.amazonaws.com" },
            "Action": "sns:Publish",
            "Resource": topic,
            "Condition": {
                "StringEquals": {
                    "AWS:SourceAccount": self.account,
                    "AWS:SourceArn": self.ses(&format!("configuration-set/{}", self.name)),
                },
            },
        }]))
    }
}

#[cfg(test)]
mod tests;
