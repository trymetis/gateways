use image::{ImageFormat, Rgba, RgbaImage};

use super::*;

const RED: Rgb<u8> = Rgb([200, 30, 30]);
const GREEN: Rgb<u8> = Rgb([30, 160, 60]);
const BLUE: Rgb<u8> = Rgb([40, 60, 190]);
const WHITE: Fill = Fill::Colour([255, 255, 255]);
const UPSIDE_DOWN: &[u8] =
    b"\xff\xe1\x00\x22Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x03\0\0\0\0\0\0";

fn file(image: impl Into<DynamicImage>, format: ImageFormat) -> Vec<u8> {
    let mut file = Cursor::new(Vec::new());
    image.into().write_to(&mut file, format).unwrap();
    file.into_inner()
}

fn picture(file: &[u8]) -> RgbaImage {
    let avatar = from_file(file, WHITE).unwrap();
    image::load_from_memory_with_format(avatar.bytes(), ImageFormat::WebP)
        .unwrap()
        .to_rgba8()
}

fn close(found: Rgba<u8>, expected: Rgb<u8>) -> bool {
    found
        .0
        .iter()
        .zip(expected.0)
        .all(|(found, expected)| found.abs_diff(expected) < 20)
}

fn striped() -> RgbImage {
    RgbImage::from_fn(300, 100, |x, _| match x {
        0..100 => RED,
        100..200 => GREEN,
        _ => BLUE,
    })
}

#[test]
fn a_wide_image_keeps_its_centre() {
    let picture = picture(&file(striped(), ImageFormat::Png));
    assert_eq!(picture.dimensions(), (128, 128));
    for (x, y) in [(4, 4), (64, 64), (123, 123)] {
        assert!(close(*picture.get_pixel(x, y), GREEN));
    }
}

#[test]
fn a_tiny_image_is_enlarged() {
    let picture = picture(&file(RgbImage::from_pixel(3, 2, BLUE), ImageFormat::Png));
    assert_eq!(picture.dimensions(), (128, 128));
    assert!(close(*picture.get_pixel(64, 64), BLUE));
}

#[test]
fn every_format_the_help_names_is_read() {
    for format in [
        ImageFormat::Png,
        ImageFormat::Jpeg,
        ImageFormat::WebP,
        ImageFormat::Gif,
        ImageFormat::Bmp,
        ImageFormat::Tiff,
        ImageFormat::Ico,
    ] {
        let image = DynamicImage::from(RgbImage::from_pixel(90, 90, RED));
        let image = if matches!(format, ImageFormat::Gif | ImageFormat::Ico) {
            DynamicImage::from(image.to_rgba8())
        } else {
            image
        };
        let picture = picture(&file(image, format));
        assert!(close(*picture.get_pixel(64, 64), RED), "{format:?}");
    }
}

#[test]
fn a_photo_is_turned_the_way_it_was_taken() {
    let photo = RgbImage::from_fn(160, 160, |_, y| if y < 80 { RED } else { BLUE });
    let mut turned = file(photo, ImageFormat::Jpeg);
    turned.splice(2..2, UPSIDE_DOWN.iter().copied());
    let picture = picture(&turned);
    assert!(close(*picture.get_pixel(64, 10), BLUE));
    assert!(close(*picture.get_pixel(64, 118), RED));
}

fn half_a_logo() -> Vec<u8> {
    let logo = RgbaImage::from_fn(500, 500, |x, _| {
        if x < 250 {
            Rgba([200, 30, 30, 255])
        } else {
            Rgba([0, 0, 0, 0])
        }
    });
    file(logo, ImageFormat::Png)
}

fn filled_with(fill: Fill) -> DynamicImage {
    let avatar = from_file(&half_a_logo(), fill).unwrap();
    image::load_from_memory_with_format(avatar.bytes(), ImageFormat::WebP).unwrap()
}

#[test]
fn a_transparent_background_takes_the_fill() {
    let picture = filled_with(Fill::Colour([40, 60, 190]));
    assert!(!picture.color().has_alpha());
    let picture = picture.to_rgba8();
    assert!(close(*picture.get_pixel(8, 64), RED));
    assert!(close(*picture.get_pixel(120, 64), BLUE));
}

#[test]
fn a_see_through_colour_is_mixed_with_the_fill() {
    let glass = RgbaImage::from_pixel(90, 90, Rgba([0, 0, 0, 51]));
    let picture = picture(&file(glass, ImageFormat::Png));
    assert!(close(*picture.get_pixel(64, 64), Rgb([204, 204, 204])));
}

#[test]
fn a_hidden_colour_never_shows_beside_the_fill() {
    let logo = decoded(&half_a_logo()).unwrap();
    let painted = painted(logo, [255, 255, 255]).into_rgb8();
    let mut colours: Vec<Rgb<u8>> = painted.pixels().copied().collect();
    colours.dedup();
    assert_eq!(colours[..2], [RED, Rgb([255, 255, 255])]);
    assert!(colours.iter().all(|colour| colours[..2].contains(colour)));
}

#[test]
fn without_a_fill_the_background_stays_transparent() {
    let picture = filled_with(Fill::None).to_rgba8();
    assert!(close(*picture.get_pixel(8, 64), RED));
    assert_eq!(picture.get_pixel(8, 64).0[3], 255);
    assert_eq!(picture.get_pixel(120, 64).0[3], 0);
}

#[test]
fn without_a_fill_a_hidden_colour_does_not_darken_the_edge() {
    let logo = decoded(&half_a_logo()).unwrap();
    let shrunk = shrunk(logo, Fill::None).into_rgba8();
    let seen = shrunk.pixels().filter(|pixel| pixel.0[3] > 40);
    assert!(seen.map(|pixel| pixel.0[0]).min() > Some(190));
}

#[test]
fn a_fill_is_read_from_long_and_short_hex_with_or_without_a_hash() {
    for text in ["3366cc", "#3366cc", "36c", "#36C"] {
        assert_eq!(text.parse(), Ok(Fill::Colour([51, 102, 204])), "{text}");
    }
}

#[test]
fn no_fill_is_read_from_its_name() {
    assert_eq!("none".parse(), Ok(Fill::None));
}

#[test]
fn a_fill_that_is_not_hex_is_refused() {
    for text in [
        "", "#", "white", "3366c", "3366cg", "##36c", "+36", "3366cc00", "é1",
    ] {
        assert_eq!(text.parse::<Fill>(), Err(FillError), "{text}");
    }
}

#[test]
fn a_picture_full_of_detail_still_fits() {
    let mut state = 7_u32;
    let noise = RgbImage::from_fn(400, 400, |_, _| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let [red, green, blue, _] = state.to_be_bytes();
        Rgb([red, green, blue])
    });
    assert_eq!(
        picture(&file(noise, ImageFormat::Png)).dimensions(),
        (128, 128)
    );
}

#[test]
fn a_file_that_is_no_image_is_refused() {
    assert!(matches!(
        from_file(b"Firing starts at noon.", WHITE),
        Err(AvatarFileError::Unrecognised)
    ));
}

#[test]
fn a_cut_off_image_is_refused() {
    let whole = file(striped(), ImageFormat::Png);
    assert!(matches!(
        from_file(&whole[..whole.len() / 2], WHITE),
        Err(AvatarFileError::Undecodable(_))
    ));
}
