//! Four f32 lanes side by side, for loops that run voices together (FM's operators). On x86-64
//! they are SSE2 registers (every x86-64 has them), in the browser WebAssembly SIMD (the
//! engine's wasm is built with it, see `.cargo/config.toml`), elsewhere plain arrays. Every
//! operation is the IEEE one a scalar loop does, lane by lane, so a vector loop and a scalar
//! loop written in the same order agree to the bit (the FM tests check this).
//!
//! The compiler did not vectorise FM's lane loops on its own (M19 found them all scalar), so
//! this spells the vectors out.

#[cfg(target_arch = "x86_64")]
use std::arch::x86_64 as arch;

/// Four lanes.
#[derive(Clone, Copy, Debug)]
pub struct F4(Inner);

#[cfg(target_arch = "x86_64")]
type Inner = arch::__m128;
#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
type Inner = std::arch::wasm32::v128;
#[cfg(not(any(
    target_arch = "x86_64",
    all(target_arch = "wasm32", target_feature = "simd128")
)))]
type Inner = [f32; 4];

// SAFETY (every `unsafe` block below): SSE2 is part of x86-64, so its intrinsics are always
// available there; the loads and stores go through references to four f32s.
#[cfg(target_arch = "x86_64")]
impl F4 {
    #[inline(always)]
    pub fn splat(x: f32) -> F4 {
        F4(unsafe { arch::_mm_set1_ps(x) })
    }
    #[inline(always)]
    pub fn load(a: &[f32; 4]) -> F4 {
        F4(unsafe { arch::_mm_loadu_ps(a.as_ptr()) })
    }
    #[inline(always)]
    pub fn store(self, a: &mut [f32; 4]) {
        unsafe { arch::_mm_storeu_ps(a.as_mut_ptr(), self.0) }
    }
    #[inline(always)]
    pub fn add(self, b: F4) -> F4 {
        F4(unsafe { arch::_mm_add_ps(self.0, b.0) })
    }
    #[inline(always)]
    pub fn sub(self, b: F4) -> F4 {
        F4(unsafe { arch::_mm_sub_ps(self.0, b.0) })
    }
    #[inline(always)]
    pub fn mul(self, b: F4) -> F4 {
        F4(unsafe { arch::_mm_mul_ps(self.0, b.0) })
    }
    /// `self.max(b)` for a finite `b`: a NaN in `self` gives `b`, as `f32::max` does.
    #[inline(always)]
    pub fn max(self, b: F4) -> F4 {
        F4(unsafe { arch::_mm_max_ps(self.0, b.0) })
    }
    /// `self.min(b)` for a finite `b` and a `self` that is not NaN.
    #[inline(always)]
    pub fn min(self, b: F4) -> F4 {
        F4(unsafe { arch::_mm_min_ps(self.0, b.0) })
    }
    #[inline(always)]
    pub fn abs(self) -> F4 {
        F4(unsafe { arch::_mm_andnot_ps(arch::_mm_set1_ps(-0.0), self.0) })
    }
    /// `if self >= b { t } else { e }`, lane by lane.
    #[inline(always)]
    pub fn ge_select(self, b: F4, t: F4, e: F4) -> F4 {
        unsafe {
            let m = arch::_mm_cmpge_ps(self.0, b.0);
            F4(arch::_mm_or_ps(
                arch::_mm_and_ps(m, t.0),
                arch::_mm_andnot_ps(m, e.0),
            ))
        }
    }
    /// `if self < b { t } else { e }`, lane by lane.
    #[inline(always)]
    pub fn lt_select(self, b: F4, t: F4, e: F4) -> F4 {
        unsafe {
            let m = arch::_mm_cmplt_ps(self.0, b.0);
            F4(arch::_mm_or_ps(
                arch::_mm_and_ps(m, t.0),
                arch::_mm_andnot_ps(m, e.0),
            ))
        }
    }
}

#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
impl F4 {
    #[inline(always)]
    pub fn splat(x: f32) -> F4 {
        F4(std::arch::wasm32::f32x4_splat(x))
    }
    #[inline(always)]
    pub fn load(a: &[f32; 4]) -> F4 {
        F4(std::arch::wasm32::f32x4(a[0], a[1], a[2], a[3]))
    }
    #[inline(always)]
    pub fn store(self, a: &mut [f32; 4]) {
        use std::arch::wasm32::f32x4_extract_lane as x;
        *a = [
            x::<0>(self.0),
            x::<1>(self.0),
            x::<2>(self.0),
            x::<3>(self.0),
        ];
    }
    #[inline(always)]
    pub fn add(self, b: F4) -> F4 {
        F4(std::arch::wasm32::f32x4_add(self.0, b.0))
    }
    #[inline(always)]
    pub fn sub(self, b: F4) -> F4 {
        F4(std::arch::wasm32::f32x4_sub(self.0, b.0))
    }
    #[inline(always)]
    pub fn mul(self, b: F4) -> F4 {
        F4(std::arch::wasm32::f32x4_mul(self.0, b.0))
    }
    /// `self.max(b)` for a finite `b`: a NaN in `self` gives `b` (pmax: `self < b ? b : self`).
    #[inline(always)]
    pub fn max(self, b: F4) -> F4 {
        F4(std::arch::wasm32::f32x4_pmax(b.0, self.0))
    }
    #[inline(always)]
    pub fn min(self, b: F4) -> F4 {
        F4(std::arch::wasm32::f32x4_pmin(self.0, b.0))
    }
    #[inline(always)]
    pub fn abs(self) -> F4 {
        F4(std::arch::wasm32::f32x4_abs(self.0))
    }
    #[inline(always)]
    pub fn ge_select(self, b: F4, t: F4, e: F4) -> F4 {
        use std::arch::wasm32::*;
        F4(v128_bitselect(t.0, e.0, f32x4_ge(self.0, b.0)))
    }
    #[inline(always)]
    pub fn lt_select(self, b: F4, t: F4, e: F4) -> F4 {
        use std::arch::wasm32::*;
        F4(v128_bitselect(t.0, e.0, f32x4_lt(self.0, b.0)))
    }
}

#[cfg(not(any(
    target_arch = "x86_64",
    all(target_arch = "wasm32", target_feature = "simd128")
)))]
impl F4 {
    #[inline(always)]
    fn map2(self, b: F4, f: impl Fn(f32, f32) -> f32) -> F4 {
        F4(std::array::from_fn(|i| f(self.0[i], b.0[i])))
    }
    #[inline(always)]
    pub fn splat(x: f32) -> F4 {
        F4([x; 4])
    }
    #[inline(always)]
    pub fn load(a: &[f32; 4]) -> F4 {
        F4(*a)
    }
    #[inline(always)]
    pub fn store(self, a: &mut [f32; 4]) {
        *a = self.0;
    }
    #[inline(always)]
    pub fn add(self, b: F4) -> F4 {
        self.map2(b, |x, y| x + y)
    }
    #[inline(always)]
    pub fn sub(self, b: F4) -> F4 {
        self.map2(b, |x, y| x - y)
    }
    #[inline(always)]
    pub fn mul(self, b: F4) -> F4 {
        self.map2(b, |x, y| x * y)
    }
    #[inline(always)]
    pub fn max(self, b: F4) -> F4 {
        self.map2(b, f32::max)
    }
    #[inline(always)]
    pub fn min(self, b: F4) -> F4 {
        self.map2(b, f32::min)
    }
    #[inline(always)]
    pub fn abs(self) -> F4 {
        F4(self.0.map(f32::abs))
    }
    #[inline(always)]
    pub fn ge_select(self, b: F4, t: F4, e: F4) -> F4 {
        F4(std::array::from_fn(|i| {
            if self.0[i] >= b.0[i] {
                t.0[i]
            } else {
                e.0[i]
            }
        }))
    }
    #[inline(always)]
    pub fn lt_select(self, b: F4, t: F4, e: F4) -> F4 {
        F4(std::array::from_fn(|i| {
            if self.0[i] < b.0[i] {
                t.0[i]
            } else {
                e.0[i]
            }
        }))
    }
}

/// Eight lanes as two [`F4`]s, read from and written to `[f32; 8]`.
#[derive(Clone, Copy, Debug)]
pub struct F8(pub F4, pub F4);

impl F8 {
    #[inline(always)]
    pub fn splat(x: f32) -> F8 {
        F8(F4::splat(x), F4::splat(x))
    }
    #[inline(always)]
    pub fn load(a: &[f32; 8]) -> F8 {
        let (lo, hi) = a.split_at(4);
        F8(
            F4::load(lo.try_into().expect("four")),
            F4::load(hi.try_into().expect("four")),
        )
    }
    #[inline(always)]
    pub fn store(self, a: &mut [f32; 8]) {
        let (lo, hi) = a.split_at_mut(4);
        self.0.store(lo.try_into().expect("four"));
        self.1.store(hi.try_into().expect("four"));
    }
    #[inline(always)]
    pub fn add(self, b: F8) -> F8 {
        F8(self.0.add(b.0), self.1.add(b.1))
    }
    #[inline(always)]
    pub fn sub(self, b: F8) -> F8 {
        F8(self.0.sub(b.0), self.1.sub(b.1))
    }
    #[inline(always)]
    pub fn mul(self, b: F8) -> F8 {
        F8(self.0.mul(b.0), self.1.mul(b.1))
    }
    #[inline(always)]
    pub fn max(self, b: F8) -> F8 {
        F8(self.0.max(b.0), self.1.max(b.1))
    }
    #[inline(always)]
    pub fn min(self, b: F8) -> F8 {
        F8(self.0.min(b.0), self.1.min(b.1))
    }
    #[inline(always)]
    pub fn abs(self) -> F8 {
        F8(self.0.abs(), self.1.abs())
    }
    #[inline(always)]
    pub fn ge_select(self, b: F8, t: F8, e: F8) -> F8 {
        F8(
            self.0.ge_select(b.0, t.0, e.0),
            self.1.ge_select(b.1, t.1, e.1),
        )
    }
    #[inline(always)]
    pub fn lt_select(self, b: F8, t: F8, e: F8) -> F8 {
        F8(
            self.0.lt_select(b.0, t.0, e.0),
            self.1.lt_select(b.1, t.1, e.1),
        )
    }
}

/// Whether this machine runs AVX (eight lanes in one register): checked once, on the control
/// side, by those that keep the answer (std caches it; nothing here allocates).
pub fn avx() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::is_x86_feature_detected!("avx")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// Eight lanes in one AVX register, with [`F8`]'s operations (and its results, to the bit).
/// Only for code compiled with AVX on (`#[target_feature(enable = "avx")]`), run only where
/// [`avx`] said yes.
///
/// # Safety
///
/// Every method needs AVX: call them only where [`avx`] returned true.
#[cfg(target_arch = "x86_64")]
#[derive(Clone, Copy, Debug)]
pub struct F8x(arch::__m256);

// The type's own docs give the one safety rule all its methods share.
#[cfg(target_arch = "x86_64")]
#[allow(clippy::missing_safety_doc)]
impl F8x {
    #[target_feature(enable = "avx")]
    #[inline]
    pub fn splat(x: f32) -> F8x {
        F8x(arch::_mm256_set1_ps(x))
    }
    #[target_feature(enable = "avx")]
    #[inline]
    pub fn load(a: &[f32; 8]) -> F8x {
        // SAFETY: reads the eight f32s `a` holds.
        F8x(unsafe { arch::_mm256_loadu_ps(a.as_ptr()) })
    }
    #[target_feature(enable = "avx")]
    #[inline]
    pub fn store(self, a: &mut [f32; 8]) {
        // SAFETY: writes the eight f32s `a` holds.
        unsafe { arch::_mm256_storeu_ps(a.as_mut_ptr(), self.0) }
    }
    #[target_feature(enable = "avx")]
    #[inline]
    pub fn add(self, b: F8x) -> F8x {
        F8x(arch::_mm256_add_ps(self.0, b.0))
    }
    #[target_feature(enable = "avx")]
    #[inline]
    pub fn sub(self, b: F8x) -> F8x {
        F8x(arch::_mm256_sub_ps(self.0, b.0))
    }
    #[target_feature(enable = "avx")]
    #[inline]
    pub fn mul(self, b: F8x) -> F8x {
        F8x(arch::_mm256_mul_ps(self.0, b.0))
    }
    #[target_feature(enable = "avx")]
    #[inline]
    pub fn max(self, b: F8x) -> F8x {
        F8x(arch::_mm256_max_ps(self.0, b.0))
    }
    #[target_feature(enable = "avx")]
    #[inline]
    pub fn min(self, b: F8x) -> F8x {
        F8x(arch::_mm256_min_ps(self.0, b.0))
    }
    #[target_feature(enable = "avx")]
    #[inline]
    pub fn abs(self) -> F8x {
        F8x(arch::_mm256_andnot_ps(arch::_mm256_set1_ps(-0.0), self.0))
    }
    #[target_feature(enable = "avx")]
    #[inline]
    pub fn ge_select(self, b: F8x, t: F8x, e: F8x) -> F8x {
        let m = arch::_mm256_cmp_ps::<{ arch::_CMP_GE_OQ }>(self.0, b.0);
        F8x(arch::_mm256_blendv_ps(e.0, t.0, m))
    }
    #[target_feature(enable = "avx")]
    #[inline]
    pub fn lt_select(self, b: F8x, t: F8x, e: F8x) -> F8x {
        let m = arch::_mm256_cmp_ps::<{ arch::_CMP_LT_OQ }>(self.0, b.0);
        F8x(arch::_mm256_blendv_ps(e.0, t.0, m))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lanes_do_what_scalars_do() {
        let a = [1.5f32, -2.25, 0.0, f32::NAN, 3.0, -0.5, 1e-9, 7.0];
        let b = [0.5f32, 4.0, -1.0, 2.0, 3.0, -0.75, 1.0, -7.0];
        let (x, y) = (F8::load(&a), F8::load(&b));
        let mut out = [0.0f32; 8];
        let check = |out: &[f32; 8], f: &dyn Fn(f32, f32) -> f32| {
            for i in 0..8 {
                let want = f(a[i], b[i]);
                assert!(
                    out[i].to_bits() == want.to_bits() || (out[i].is_nan() && want.is_nan()),
                    "lane {i}: {} against {want}",
                    out[i]
                );
            }
        };
        x.add(y).store(&mut out);
        check(&out, &|p, q| p + q);
        x.sub(y).store(&mut out);
        check(&out, &|p, q| p - q);
        x.mul(y).store(&mut out);
        check(&out, &|p, q| p * q);
        x.max(y).store(&mut out);
        check(&out, &f32::max);
        x.abs().store(&mut out);
        check(&out, &|p, _| p.abs());
        x.ge_select(y, F8::splat(1.0), F8::splat(2.0))
            .store(&mut out);
        check(&out, &|p, q| if p >= q { 1.0 } else { 2.0 });
        x.lt_select(y, F8::splat(1.0), F8::splat(2.0))
            .store(&mut out);
        check(&out, &|p, q| if p < q { 1.0 } else { 2.0 });
        F8::splat(-0.0).abs().store(&mut out);
        assert!(out.iter().all(|v| v.to_bits() == 0));
        #[cfg(target_arch = "x86_64")]
        if avx() {
            // SAFETY: this machine runs AVX.
            unsafe { avx_lanes(&a, &b) };
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx")]
    fn avx_lanes(a: &[f32; 8], b: &[f32; 8]) {
        let (x, y) = (F8x::load(a), F8x::load(b));
        let (p, q) = (F8::load(a), F8::load(b));
        let same = |u: F8x, v: F8| {
            let (mut o1, mut o2) = ([0.0f32; 8], [0.0f32; 8]);
            u.store(&mut o1);
            v.store(&mut o2);
            for i in 0..8 {
                assert!(o1[i].to_bits() == o2[i].to_bits() || (o1[i].is_nan() && o2[i].is_nan()));
            }
        };
        same(x.add(y), p.add(q));
        same(x.sub(y), p.sub(q));
        same(x.mul(y), p.mul(q));
        same(x.max(y), p.max(q));
        same(x.min(F8x::splat(2.0)), p.min(F8::splat(2.0)));
        same(x.abs(), p.abs());
        same(
            x.ge_select(y, F8x::splat(1.0), F8x::splat(2.0)),
            p.ge_select(q, F8::splat(1.0), F8::splat(2.0)),
        );
        same(
            x.lt_select(y, F8x::splat(1.0), F8x::splat(2.0)),
            p.lt_select(q, F8::splat(1.0), F8::splat(2.0)),
        );
    }
}
