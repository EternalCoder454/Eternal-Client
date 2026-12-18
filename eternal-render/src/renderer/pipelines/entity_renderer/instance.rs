//! Eternal: the per-instance record of one (entity, part) draw, packed small
//! because a crowd copies thousands of them into the frame's buffer.

/// Per-instance data for one (entity, part) draw, fed as instance-rate vertex
/// attributes (binding 1, `INSTANCED_BUFFERS`): the model matrix's top three
/// rows, tint, overlay, and uv scroll, alpha cutoff and light lane.
///
/// Eternal: 76 bytes, where four f32 columns, tint and overlay took 112;
/// copying the record into the mapped buffer was a measurable share of a
/// busy lobby's frame. Every value reaches the shader as before:
/// - every part, entity and GUI transform is affine, so the bottom row (always
///   exactly 0, 0, 0, 1) is left for the shader to put back;
/// - tints are half floats, not 8-bit, because some are lerped (`jeb_` sheep, a
///   wet wolf's shade, the warden's pulsing layers, an invisible mob's alpha
///   times another tint's);
/// - overlays are `OverlayTexture` texels, 8-bit by construction, so unorm8
///   carries them exactly.
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct EntityInstance {
    model_rows: [[f32; 4]; 3],
    tint: [u16; 4],
    overlay_color: [u8; 4],
    uv_params: [f32; 4],
}

const _: () = assert!(size_of::<EntityInstance>() == 76);

impl EntityInstance {
    pub(crate) fn new(
        model: glam::Mat4,
        tint: [f32; 4],
        overlay_color: [f32; 4],
        uv_params: [f32; 4],
    ) -> Self {
        Self::packed(
            model,
            pack_tint(tint),
            pack_overlay(overlay_color),
            uv_params,
        )
    }

    /// [`Self::new`] with the tint and overlay already packed, for the
    /// loops that write one member's values into each of its parts.
    pub(crate) fn packed(
        model: glam::Mat4,
        tint: PackedTint,
        overlay_color: PackedOverlay,
        uv_params: [f32; 4],
    ) -> Self {
        Self {
            model_rows: affine_rows(model),
            tint,
            overlay_color,
            uv_params,
        }
    }

    /// This instance in another tint: a glowing entity's outline copy.
    pub(crate) fn with_tint(self, tint: [f32; 4]) -> Self {
        Self {
            tint: pack_tint(tint),
            ..self
        }
    }

    pub(crate) fn with_alpha_cutoff(mut self, cutoff: f32) -> Self {
        self.uv_params[2] = cutoff;
        self
    }
}

/// A tint as four IEEE half floats (`VertexFormat::Float16x4`).
pub(crate) type PackedTint = [u16; 4];
/// An overlay colour as unorm8 (`VertexFormat::Unorm8x4`).
pub(crate) type PackedOverlay = [u8; 4];

/// `m`'s top three rows. The shader rebuilds the matrix with (0, 0, 0, 1)
/// under them (`entity.vert`, the shader-pack entity prelude).
fn affine_rows(m: glam::Mat4) -> [[f32; 4]; 3] {
    let t = m.transpose();
    // A product of affine matrices keeps its bottom row exactly (its terms
    // are zeros and a one); a general `inverse()` in the chain can leave it
    // an ulp off, which dropping it can't make visible. A NaN pose is let
    // through as it was before.
    debug_assert!(
        t.w_axis.abs_diff_eq(glam::Vec4::W, 1e-4) || !m.is_finite(),
        "entity instance transforms must be affine: {m:?}"
    );
    [
        t.x_axis.to_array(),
        t.y_axis.to_array(),
        t.z_axis.to_array(),
    ]
}

pub(crate) fn pack_tint(tint: [f32; 4]) -> PackedTint {
    tint.map(f32_to_f16)
}

pub(crate) fn pack_overlay(color: [f32; 4]) -> PackedOverlay {
    let packed = color.map(|c| (c * 255.0).round() as u8);
    debug_assert!(
        packed
            .iter()
            .zip(color)
            .all(|(&n, c)| f32::from(n) / 255.0 == c),
        "entity overlay colours are 8-bit: {color:?}"
    );
    packed
}

/// `x` as an IEEE 754 half float's bits, rounded to nearest, ties to even.
fn f32_to_f16(x: f32) -> u16 {
    let bits = x.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exponent = ((bits >> 23) & 0xff) as i32;
    let mantissa = bits & 0x7f_ffff;
    if exponent == 0xff {
        // Infinity stays infinite; a NaN stays a (quiet) NaN.
        return sign | 0x7c00 | (if mantissa != 0 { 0x200 } else { 0 });
    }
    let half_exponent = exponent - 127 + 15;
    if half_exponent >= 0x1f {
        return sign | 0x7c00;
    }
    if half_exponent <= 0 {
        // A subnormal half, or zero: the full significand shifted down.
        if half_exponent < -10 {
            return sign;
        }
        let significand = mantissa | 0x80_0000;
        let shift = (14 - half_exponent) as u32;
        let mut half = significand >> shift;
        let rest = significand & ((1 << shift) - 1);
        let halfway = 1 << (shift - 1);
        if rest > halfway || (rest == halfway && (half & 1) == 1) {
            half += 1;
        }
        return sign | half as u16;
    }
    // A carry out of the mantissa rounds up into the exponent, as it should
    // (to infinity past the largest half).
    let mut half = ((half_exponent as u32) << 10) | (mantissa >> 13);
    let rest = mantissa & 0x1fff;
    if rest > 0x1000 || (rest == 0x1000 && (half & 1) == 1) {
        half += 1;
    }
    sign | half as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A half float's value, as the GPU reads a `Float16x4` attribute.
    fn f16_to_f32(h: u16) -> f32 {
        let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
        let exponent = i32::from((h >> 10) & 0x1f);
        let mantissa = f32::from(h & 0x3ff);
        sign * match exponent {
            0 => mantissa * 2f32.powi(-24),
            0x1f if mantissa == 0.0 => f32::INFINITY,
            0x1f => f32::NAN,
            _ => (1.0 + mantissa / 1024.0) * 2f32.powi(exponent - 15),
        }
    }

    /// The matrix the shader rebuilds from the rows.
    fn rebuilt(rows: [[f32; 4]; 3]) -> glam::Mat4 {
        glam::Mat4::from_cols_array_2d(&[rows[0], rows[1], rows[2], [0.0, 0.0, 0.0, 1.0]])
            .transpose()
    }

    /// Affine transforms of the kinds entity poses chain (turns, mirrors,
    /// squashes, offsets) come back from three rows bit for bit.
    #[test]
    fn affine_rows_rebuild_the_matrix() {
        let samples = [
            glam::Mat4::IDENTITY,
            glam::Mat4::from_translation(glam::Vec3::new(12.5, -3.25, 1e4)),
            glam::Mat4::from_scale(glam::Vec3::new(-1.0, 1.0, 1.0))
                * glam::Mat4::from_rotation_y(0.7)
                * glam::Mat4::from_translation(glam::Vec3::new(0.1, 1.5, -0.3)),
            glam::Mat4::from_translation(glam::Vec3::new(400.0, 70.0, -12.0))
                * glam::Mat4::from_rotation_z(1.3)
                * glam::Mat4::from_scale(glam::Vec3::new(0.9375, 0.9375, -0.9375))
                * glam::Mat4::from_rotation_x(-2.1),
        ];
        for m in samples {
            let rows = EntityInstance::new(m, [1.0; 4], [0.0, 0.0, 0.0, 1.0], [0.0; 4]).model_rows;
            assert_eq!(rebuilt(rows).to_cols_array(), m.to_cols_array(), "{m:?}");
        }
    }

    /// Every 8-bit overlay channel `n / 255` decodes back to the same f32,
    /// as a unorm8 attribute reads `n / 255`.
    #[test]
    fn overlay_unorm8_round_trips() {
        for n in 0..=255u8 {
            let c = f32::from(n) / 255.0;
            let packed = pack_overlay([c; 4]);
            assert_eq!(packed, [n; 4]);
            assert_eq!(f32::from(packed[0]) / 255.0, c);
        }
    }

    /// Every finite half survives a trip through f32, so the conversion
    /// rounds to the nearest half; tints land within half a half-ulp.
    #[test]
    fn tint_half_floats_round_trip() {
        for h in 0..=u16::MAX {
            let value = f16_to_f32(h);
            if value.is_finite() {
                assert_eq!(f32_to_f16(value), h, "{h:#06x} = {value}");
            }
        }
        assert_eq!(f32_to_f16(1.0), 0x3c00);
        assert_eq!(f32_to_f16(0.5), 0x3800);
        assert_eq!(f32_to_f16(0.75), 0x3a00);
        assert_eq!(f32_to_f16(1e6), 0x7c00);
        assert_eq!(f32_to_f16(f32::INFINITY), 0x7c00);
        assert!(f16_to_f32(f32_to_f16(f32::NAN)).is_nan());
        for n in 0..=255u8 {
            let c = f32::from(n) / 255.0;
            let back = f16_to_f32(f32_to_f16(c));
            assert!(
                (back - c).abs() <= c.max(2f32.powi(-14)) * 2f32.powi(-11),
                "{c}"
            );
        }
    }
}
