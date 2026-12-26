use std::io::Cursor;
use std::str::FromStr;

use bytes::Bytes;
use image::imageops::FilterType;
use image::{
    DynamicImage, GenericImageView, ImageDecoder, ImageError, ImageReader, Rgb, RgbImage, Rgba,
};
use image_webp::{ColorType, EncoderParams, EncodingError, WebPEncoder};
use metis_gateway_contract::account::{AVATAR_PIXELS, Avatar, AvatarError};

const QUALITIES: [u8; 7] = [95, 85, 75, 60, 45, 30, 15];
const NO_FILL: &str = "none";

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a fill is `none`, or a colour of 3 or 6 hexadecimal digits such as 1a73e8")]
pub struct FillError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fill {
    Colour([u8; 3]),
    None,
}

impl FromStr for Fill {
    type Err = FillError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text == NO_FILL {
            return Ok(Self::None);
        }
        let digits = text.strip_prefix('#').unwrap_or(text);
        if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return Err(FillError);
        }
        let number = u32::from_str_radix(digits, 16).map_err(|_| FillError)?;
        let [_, red, green, blue] = number.to_be_bytes();
        match digits.len() {
            6 => Ok(Self::Colour([red, green, blue])),
            3 => Ok(Self::Colour(
                [green % 16, blue / 16, blue % 16].map(|digit| digit * 17),
            )),
            _ => Err(FillError),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AvatarFileError {
    #[error("it is not a PNG, JPEG, WebP, GIF, BMP, TIFF or ICO image")]
    Unrecognised,
    #[error("the image is damaged or too large")]
    Undecodable(#[source] ImageError),
    #[error("the picture cannot be made")]
    Unencodable(#[source] EncodingError),
    #[error(transparent)]
    Refused(#[from] AvatarError),
}

fn decoded(file: &[u8]) -> Result<DynamicImage, AvatarFileError> {
    let reader = ImageReader::new(Cursor::new(file))
        .with_guessed_format()
        .map_err(|error| AvatarFileError::Undecodable(ImageError::IoError(error)))?;
    if reader.format().is_none() {
        return Err(AvatarFileError::Unrecognised);
    }
    let decode = || {
        let mut decoder = reader.into_decoder()?;
        let orientation = decoder.orientation()?;
        let mut image = DynamicImage::from_decoder(decoder)?;
        image.apply_orientation(orientation);
        Ok(image)
    };
    decode().map_err(|error| match error {
        ImageError::Unsupported(_) => AvatarFileError::Unrecognised,
        error => AvatarFileError::Undecodable(error),
    })
}

fn divided(sum: u16, by: u8) -> u8 {
    let rounded = (sum + u16::from(by / 2)).checked_div(u16::from(by));
    u8::try_from(rounded.unwrap_or(0)).unwrap_or(u8::MAX)
}

fn painted(image: DynamicImage, fill: [u8; 3]) -> DynamicImage {
    if !image.color().has_alpha() {
        return image;
    }
    let image = image.into_rgba8();
    let painted = RgbImage::from_fn(image.width(), image.height(), |x, y| {
        let [red, green, blue, alpha] = image.get_pixel(x, y).0;
        let mixed = |colour: u8, fill: u8| {
            let seen = u16::from(colour) * u16::from(alpha);
            divided(seen + u16::from(fill) * u16::from(u8::MAX - alpha), u8::MAX)
        };
        Rgb([
            mixed(red, fill[0]),
            mixed(green, fill[1]),
            mixed(blue, fill[2]),
        ])
    });
    DynamicImage::ImageRgb8(painted)
}

fn resized(image: &DynamicImage) -> DynamicImage {
    image.resize_to_fill(AVATAR_PIXELS, AVATAR_PIXELS, FilterType::Lanczos3)
}

fn resized_with_transparency(image: DynamicImage) -> DynamicImage {
    let mut image = image.into_rgba8();
    for Rgba([red, green, blue, alpha]) in image.pixels_mut() {
        for colour in [red, green, blue] {
            *colour = divided(u16::from(*colour) * u16::from(*alpha), u8::MAX);
        }
    }
    let mut image = resized(&DynamicImage::ImageRgba8(image)).into_rgba8();
    for Rgba([red, green, blue, alpha]) in image.pixels_mut() {
        for colour in [red, green, blue] {
            *colour = divided(u16::from(*colour) * u16::from(u8::MAX), *alpha);
        }
    }
    DynamicImage::ImageRgba8(image)
}

fn shrunk(image: DynamicImage, fill: Fill) -> DynamicImage {
    match fill {
        Fill::Colour(fill) => resized(&painted(image, fill)),
        Fill::None if image.color().has_alpha() => resized_with_transparency(image),
        Fill::None => resized(&image),
    }
}

fn encoded(image: &DynamicImage, quality: u8) -> Result<Bytes, AvatarFileError> {
    let mut params = EncoderParams::default();
    params.use_lossy = true;
    params.lossy_quality = quality;
    let mut file = Vec::new();
    let mut encoder = WebPEncoder::new(&mut file);
    encoder.set_params(params);
    let (width, height) = image.dimensions();
    let (pixels, colours) = if image.color().has_alpha() {
        (image.to_rgba8().into_raw(), ColorType::Rgba8)
    } else {
        (image.to_rgb8().into_raw(), ColorType::Rgb8)
    };
    encoder
        .encode(&pixels, width, height, colours)
        .map_err(AvatarFileError::Unencodable)?;
    Ok(Bytes::from(file))
}

pub fn from_file(bytes: &[u8], fill: Fill) -> Result<Avatar, AvatarFileError> {
    let image = shrunk(decoded(bytes)?, fill);
    for quality in QUALITIES {
        match Avatar::try_from(encoded(&image, quality)?) {
            Err(AvatarError::TooLarge) => {}
            made => return Ok(made?),
        }
    }
    Err(AvatarError::TooLarge.into())
}

#[cfg(test)]
mod tests;
