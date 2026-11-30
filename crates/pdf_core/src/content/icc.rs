//! ICC renk yönetimi (ISO 32000-1, 8.6.5.5).
//!
//! `/ICCBased` uzaylarının gömülü ICC profili, `tintbox` (saf Rust CMM)
//! üzerinden hedef sRGB uzayına çevrilir. Dönüşüm başarısız olursa çağrıcı
//! bileşenleri doğrudan cihaz değeri olarak kullanır.

use tintbox::profile::header::RenderingIntent;
use tintbox::profile::virtuals::build_srgb_profile;
use tintbox::profile::Profile;
use tintbox::transform::Transform;

/// Gömülü ICC profilinden geçirip sRGB üretir.
///
/// `profile` ham ICC baytları, `components` giriş kanal sayısıdır
/// (1 = gri, 3 = RGB, 4 = CMYK). Sonuç 0.0–1.0 aralığındadır.
pub fn transform_to_srgb(profile: &[u8], components: &[f64]) -> Option<[f64; 3]> {
    if profile.len() < 128 || components.is_empty() {
        return None;
    }
    let source = Profile::open(profile).ok()?;
    let srgb = build_srgb_profile();
    let target = Profile::from_writable(&srgb).ok()?;
    let transform =
        Transform::new_simple(&source, &target, RenderingIntent::Perceptual, false).ok()?;

    let mut input = [0.0f32; 4];
    for (slot, value) in input.iter_mut().zip(components.iter().take(4)) {
        *slot = *value as f32;
    }
    let mut output = [0.0f32; 3];
    transform.do_transform_float(&input[..components.len().min(4)], &mut output, 1);
    Some([
        f64::from(output[0]).clamp(0.0, 1.0),
        f64::from(output[1]).clamp(0.0, 1.0),
        f64::from(output[2]).clamp(0.0, 1.0),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use tintbox::profile::serialize::save_to_mem;

    #[test]
    fn srgb_profile_roundtrips_approximately() {
        let profile = save_to_mem(&build_srgb_profile()).unwrap();
        let color = transform_to_srgb(&profile, &[0.25, 0.5, 0.75]).unwrap();
        // sRGB → sRGB dönüşümü yaklaşık özdeş olmalı.
        assert!((color[0] - 0.25).abs() < 0.05, "{color:?}");
        assert!((color[1] - 0.5).abs() < 0.05, "{color:?}");
        assert!((color[2] - 0.75).abs() < 0.05, "{color:?}");
    }

    #[test]
    fn invalid_profile_returns_none() {
        assert!(transform_to_srgb(&[0u8; 16], &[0.5]).is_none());
    }
}
