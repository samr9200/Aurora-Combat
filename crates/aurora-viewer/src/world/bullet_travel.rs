//! Visual motion for fast, narrow projectiles. ImprovedTerseObjectUpdate
//! keeps full-precision position, but clips each velocity component at 128.
use super::objects::Object;
use crate::build::edits::{FLAGS_TEMPORARY_ON_REZ, FLAGS_USE_PHYSICS};
use aurora_net::objects::TerseUpdate;
use glam::Vec3;

pub(super) fn root_volume(o: &Object) -> bool {
    o.pcode == aurora_prim::params::LL_PCODE_VOLUME && o.parent_id == 0 && !o.is_attachment() && !o.is_client_preview()
}

pub(super) fn candidate(o: &Object, t: &TerseUpdate) -> bool {
    if t.is_avatar || t.state != 0 || t.velocity.abs().max_element() != 128.0 || !root_volume(o) {
        return false;
    }
    // Include small physical rounds and long, thin tracer prims, even if
    // the latter arrive without temporary-on-rez flags. Exclude vehicles.
    let size = o.scale.abs();
    let thin = size.to_array().into_iter().filter(|&v| v <= 0.30).count() >= 2;
    let tracer = size.max_element() >= 1.0 && size.max_element() <= 16.0;
    thin && (tracer || (size.max_element() < 1.0 && o.update_flags & (FLAGS_USE_PHYSICS | FLAGS_TEMPORARY_ON_REZ) != 0))
}

/// Estimate speed along the observed displacement using only unsaturated
/// components. Dividing displacement by arrival time would turn network
/// jitter into speed changes. Decline ambiguous and inconsistent fits.
pub(super) fn fit(delta: Vec3, raw: Vec3, gap: f64) -> Option<Vec3> {
    if !(0.002..=0.18).contains(&gap) || !(0.25..=80.0).contains(&delta.length()) || !raw.is_finite() {
        return None;
    }
    let dir = delta.normalize();
    let clipped = raw.abs().cmpge(Vec3::splat(128.0));
    let free = Vec3::select(clipped, Vec3::ZERO, dir);
    let denom = free.length_squared();
    if !clipped.any() || denom < 0.0025 {
        return None;
    }
    let speed = free.dot(raw) / denom;
    if !(128.0..=512.0).contains(&speed) {
        return None;
    }
    let fitted = dir * speed;
    // A turn, collision or bounce can make the last segment disagree
    // with the instantaneous velocity. Never keep a fit across one.
    if (fitted.clamp(Vec3::splat(-128.0), Vec3::splat(128.0)) - raw).abs().max_element() > 2.0 {
        return None;
    }
    Some(Vec3::select(clipped, fitted, raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battle_clipped_travel_ignores_arrival_jitter_and_rejects_bad_reports() {
        let true_v = Vec3::new(48.0, -197.0, 0.0);
        let raw = Vec3::new(48.0, -128.0, 0.0);
        let delta = true_v * (2.0 / 45.0);
        for gap in [0.014, 0.045, 0.083] {
            assert!(fit(delta, raw, gap).unwrap().distance(true_v) < 0.01);
        }
        assert!(fit(delta, raw, 0.4).is_none());
        assert!(fit(-delta, raw, 0.045).is_none());
        assert!(fit(delta, raw * 0.9, 0.045).is_none());
        assert!(fit(Vec3::ZERO, raw, 0.045).is_none());
        assert!(fit(Vec3::NAN, raw, 0.045).is_none());
        assert!(fit(Vec3::X * 9.0, Vec3::X * 128.0, 0.045).is_none());
        assert!(fit(delta, raw + Vec3::Z * 32.0, 0.045).is_none());
    }
}
