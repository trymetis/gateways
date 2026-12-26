use aws_sdk_s3::Client;
use aws_sdk_s3::error::ProvideErrorMetadata as _;
use aws_sdk_s3::types::{
    BucketLocationConstraint, CorsConfiguration, CorsRule, CreateBucketConfiguration, Delete,
    ObjectIdentifier,
};

use super::aws::refused;
use super::{Site, tolerating};
use crate::error::CliError;
use crate::output::print_progress;

const FIRST_REGION: &str = "us-east-1";
const NO_BUCKET: &str = "NoSuchBucket";

impl Site {
    fn s3(&self) -> Client {
        Client::from_conf(
            aws_sdk_s3::config::Builder::from(&self.config)
                .force_path_style(self.config.endpoint_url().is_some())
                .build(),
        )
    }

    pub(super) async fn make_bucket(&self) -> Result<(), CliError> {
        let s3 = self.s3();
        let elsewhere = (self.region != FIRST_REGION).then(|| {
            CreateBucketConfiguration::builder()
                .location_constraint(BucketLocationConstraint::from(self.region.as_str()))
                .build()
        });
        let created = s3
            .create_bucket()
            .bucket(&self.bucket)
            .set_create_bucket_configuration(elsewhere)
            .send()
            .await;
        match created {
            Ok(_) => {}
            Err(error) if error.code() == Some("BucketAlreadyOwnedByYou") => {}
            Err(error) => return Err(refused("create the bucket")(error).into()),
        }
        s3.put_bucket_policy()
            .bucket(&self.bucket)
            .policy(self.place().of_bucket())
            .send()
            .await
            .map_err(refused("let SES write to the bucket"))?;
        Ok(())
    }

    pub async fn allow_app(&self, origin: &str) -> Result<(), CliError> {
        let step = "let the app use the bucket";
        let rule = CorsRule::builder()
            .allowed_origins(origin)
            .allowed_methods("GET")
            .allowed_methods("PUT")
            .allowed_headers("content-type")
            .expose_headers("ETag")
            .build()
            .map_err(refused(step))?;
        let rules = CorsConfiguration::builder()
            .cors_rules(rule)
            .build()
            .map_err(refused(step))?;
        self.s3()
            .put_bucket_cors()
            .bucket(&self.bucket)
            .cors_configuration(rules)
            .send()
            .await
            .map_err(refused(step))?;
        Ok(())
    }

    pub async fn purge(&self) -> Result<(), CliError> {
        let s3 = self.s3();
        let mut deleted = 0_usize;
        loop {
            let listed = match s3.list_objects_v2().bucket(&self.bucket).send().await {
                Ok(listed) => listed,
                Err(error) if error.code() == Some("NoSuchBucket") => {
                    return Ok(());
                }
                Err(error) => return Err(refused("list the bucket")(error).into()),
            };
            let objects: Vec<ObjectIdentifier> = listed
                .contents()
                .iter()
                .filter_map(|object| ObjectIdentifier::builder().key(object.key()?).build().ok())
                .collect();
            if objects.is_empty() {
                break;
            }
            deleted += objects.len();
            let step = "empty the bucket";
            let objects = Delete::builder()
                .set_objects(Some(objects))
                .quiet(true)
                .build()
                .map_err(refused(step))?;
            s3.delete_objects()
                .bucket(&self.bucket)
                .delete(objects)
                .send()
                .await
                .map_err(refused(step))?;
            print_progress(&format!("{deleted} files are deleted"));
        }
        let bucket = s3.delete_bucket().bucket(&self.bucket).send().await;
        tolerating(bucket, NO_BUCKET, "delete the bucket")?;
        print_progress("The file storage is deleted");
        Ok(())
    }
}
