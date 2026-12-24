use metis_gateway_contract::backend::BackendError;
use metis_gateway_contract::platform::Platform;
use uuid::Builder;

const RANDOM_BYTES: usize = 10;

fn millis(platform: &dyn Platform) -> u64 {
    u64::try_from(platform.now().as_millisecond()).unwrap_or(0)
}

pub fn uuid(platform: &dyn Platform) -> Result<String, BackendError> {
    let mut random = [0_u8; RANDOM_BYTES];
    platform
        .fill_random(&mut random)
        .map_err(BackendError::new)?;
    Ok(
        Builder::from_unix_timestamp_millis(millis(platform), &random)
            .into_uuid()
            .to_string(),
    )
}

pub fn sequence(platform: &dyn Platform) -> Result<impl FnMut() -> String, BackendError> {
    let mut random = [0_u8; RANDOM_BYTES];
    platform
        .fill_random(&mut random)
        .map_err(BackendError::new)?;
    let millis = millis(platform);
    let mut next = 0_u16;
    Ok(move || {
        next = next.wrapping_add(1);
        let mut bytes = random;
        let [high, low] = next.to_be_bytes();
        bytes[RANDOM_BYTES - 2] ^= high;
        bytes[RANDOM_BYTES - 1] ^= low;
        Builder::from_unix_timestamp_millis(millis, &bytes)
            .into_uuid()
            .to_string()
    })
}
