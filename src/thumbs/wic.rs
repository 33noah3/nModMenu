//! WIC image encoding (crop + Fant scale + JPEG quality) and decoding (JPEG/PNG -> PBGRA).

use windows::{
    Win32::{
        Foundation::*,
        Graphics::Imaging::*,
        System::Com::{StructuredStorage::*, *},
    },
    core::*,
};

/// Minimal x64 Win32 `VARIANT` for `VT_R4` (`ImageQuality` float property on WIC JPEG encoder),
/// avoiding an extra `Win32_System_Ole` crate feature flag.
#[repr(C)]
struct VariantR4 {
    vt: u16,
    reserved: [u16; 3],
    val: f32,
    pad: [u32; 3],
}

unsafe fn set_jpeg_quality(bag: &IPropertyBag2, quality: f32) -> HRESULT {
    let mut prop_name: Vec<u16> = "ImageQuality\0".encode_utf16().collect();
    let pb = PROPBAG2 {
        pstrName: PWSTR(prop_name.as_mut_ptr()),
        ..Default::default()
    };
    let var = VariantR4 {
        vt: 4, // VT_R4
        reserved: [0; 3],
        val: quality.clamp(0.1, 1.0),
        pad: [0; 3],
    };
    // IPropertyBag2 vtable: 0=QI, 1=AddRef, 2=Release, 3=Read, 4=Write.
    type WriteFn = unsafe extern "system" fn(
        *mut core::ffi::c_void,
        u32,
        *const PROPBAG2,
        *const VariantR4,
    ) -> HRESULT;
    let raw = bag.as_raw();
    let vtbl = *(raw as *const *const usize);
    let write_fn: WriteFn = core::mem::transmute(*vtbl.add(4));
    write_fn(raw, 1, &pb, &var)
}

/// Decoded premultiplied BGRA32 image ready for fast upload to any `ID2D1RenderTarget`.
#[derive(Clone, Debug)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

unsafe fn wic_factory() -> Result<IWICImagingFactory> {
    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
}

/// Decodes JPEG/PNG bytes into premultiplied BGRA32 pixels via WIC.
pub fn decode_pbgra(encoded: &[u8]) -> Result<DecodedImage> {
    if encoded.is_empty() {
        return Err(Error::from(E_INVALIDARG));
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let wic = wic_factory()?;
        let stream = wic.CreateStream()?;
        stream.InitializeFromMemory(encoded)?;
        let decoder = wic.CreateDecoderFromStream(
            &stream,
            std::ptr::null(),
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = decoder.GetFrame(0)?;
        let mut w = 0u32;
        let mut h = 0u32;
        frame.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 || w > 4096 || h > 4096 {
            return Err(Error::from(E_FAIL));
        }
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let stride = w.checked_mul(4).ok_or(Error::from(E_FAIL))?;
        let total = (stride as usize)
            .checked_mul(h as usize)
            .ok_or(Error::from(E_FAIL))?;
        let mut pixels = vec![0u8; total];
        conv.CopyPixels(std::ptr::null(), stride, &mut pixels)?;
        Ok(DecodedImage {
            width: w,
            height: h,
            pixels,
        })
    }
}

/// Crops (optional), scales with WIC Fant filter, and encodes a 32bpp BGRA buffer to JPEG.
pub fn encode_jpeg_from_bgra(
    bgra: &[u8],
    src_w: u32,
    src_h: u32,
    crop: Option<(u32, u32, u32, u32)>,
    dst_w: u32,
    dst_h: u32,
    quality: f32,
) -> Result<Vec<u8>> {
    let stride = src_w.checked_mul(4).ok_or(Error::from(E_INVALIDARG))?;
    let expected = (stride as usize)
        .checked_mul(src_h as usize)
        .ok_or(Error::from(E_INVALIDARG))?;
    if bgra.len() < expected || src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return Err(Error::from(E_INVALIDARG));
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let wic = wic_factory()?;
        let bitmap = wic.CreateBitmapFromMemory(
            src_w,
            src_h,
            &GUID_WICPixelFormat32bppBGRA,
            stride,
            &bgra[..expected],
        )?;

        let source: IWICBitmapSource = if let Some((cx, cy, cw, ch)) = crop {
            let x = cx.min(src_w.saturating_sub(1));
            let y = cy.min(src_h.saturating_sub(1));
            let w = cw.min(src_w - x).max(1);
            let h = ch.min(src_h - y).max(1);
            let clipper = wic.CreateBitmapClipper()?;
            clipper.Initialize(
                &bitmap,
                &WICRect {
                    X: x as i32,
                    Y: y as i32,
                    Width: w as i32,
                    Height: h as i32,
                },
            )?;
            clipper.cast()?
        } else {
            bitmap.cast()?
        };

        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(&source, dst_w, dst_h, WICBitmapInterpolationModeFant)?;

        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(
            &scaler,
            &GUID_WICPixelFormat24bppBGR,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;

        let mem_stream: IStream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
        let enc = wic.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
        enc.Initialize(&mem_stream, WICBitmapEncoderNoCache)?;

        let mut frame = None;
        let mut props: Option<IPropertyBag2> = None;
        enc.CreateNewFrame(&mut frame, &mut props)?;
        let f = frame.ok_or(Error::from(E_FAIL))?;

        if let Some(bag) = &props {
            let _ = set_jpeg_quality(bag, quality);
        }

        f.Initialize(props.as_ref())?;
        f.SetSize(dst_w, dst_h)?;
        let mut fmt = GUID_WICPixelFormat24bppBGR;
        f.SetPixelFormat(&mut fmt)?;
        f.WriteSource(&conv, std::ptr::null())?;
        f.Commit()?;
        enc.Commit()?;

        let mut stat = STATSTG::default();
        mem_stream.Stat(&mut stat, STATFLAG_NONAME)?;
        let len = stat.cbSize as usize;
        let mut new_pos = 0u64;
        mem_stream.Seek(0, STREAM_SEEK_SET, Some(&mut new_pos))?;
        let mut out = vec![0u8; len];
        let mut read = 0u32;
        mem_stream
            .Read(out.as_mut_ptr().cast(), len as u32, Some(&mut read))
            .ok()?;
        out.truncate(read as usize);
        Ok(out)
    }
}

/// Generates a synthetic gradient + studio horizon + car-silhouette JPEG for `--shots`
/// and offline tests (zero game assets, zero network).
pub fn generate_sample_thumb_jpeg() -> Result<Vec<u8>> {
    let w = super::THUMB_W;
    let h = super::THUMB_H;
    let mut bgra = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let fy = y as f32 / (h - 1) as f32;
        for x in 0..w {
            let fx = x as f32 / (w - 1) as f32;
            // Warm Vice sunset sky above horizon, cool asphalt studio floor below.
            let (mut r, mut g, mut b) = if fy < 0.62 {
                let t = fy / 0.62;
                (
                    (36.0 + 185.0 * t + 35.0 * fx) as f32,
                    (28.0 + 78.0 * t + 18.0 * (1.0 - fx)) as f32,
                    (78.0 + 96.0 * (1.0 - t) + 25.0 * fx) as f32,
                )
            } else {
                let t = (fy - 0.62) / 0.38;
                (
                    (48.0 - 24.0 * t) as f32,
                    (36.0 - 18.0 * t) as f32,
                    (58.0 - 22.0 * t) as f32,
                )
            };

            // Soft spotlight ellipse under the car.
            let dx = (fx - 0.50) / 0.34;
            let dy = (fy - 0.72) / 0.14;
            let spot = (1.0 - (dx * dx + dy * dy)).max(0.0);
            r += spot * 42.0;
            g += spot * 28.0;
            b += spot * 48.0;

            // Stylized low-slung sports coupe silhouette (pure math, synthetic test graphic).
            let body = fx >= 0.19 && fx <= 0.81 && fy >= 0.48 && fy <= 0.70;
            let cabin = fx >= 0.34 && fx <= 0.67 && fy >= 0.36 && fy <= 0.50
                && (fy - 0.36) * 2.4 >= (0.45 - fx).max(0.0)
                && (fy - 0.36) * 2.0 >= (fx - 0.58).max(0.0);
            let wheel_l = ((fx - 0.31) * 1.78).powi(2) + (fy - 0.69).powi(2) < 0.011;
            let wheel_r = ((fx - 0.69) * 1.78).powi(2) + (fy - 0.69).powi(2) < 0.011;

            if wheel_l || wheel_r {
                r = 22.0;
                g = 22.0;
                b = 28.0;
            } else if cabin {
                let sheen = (1.0 - ((fy - 0.36) / 0.14)).clamp(0.0, 1.0);
                r = 46.0 + 70.0 * sheen;
                g = 52.0 + 92.0 * sheen;
                b = 86.0 + 110.0 * sheen;
            } else if body {
                let gloss = (1.0 - ((fy - 0.48) / 0.22)).clamp(0.0, 1.0);
                r = 215.0 * (0.45 + 0.55 * gloss);
                g = 68.0 * (0.45 + 0.55 * gloss) + 40.0 * fx;
                b = 148.0 * (0.55 + 0.45 * gloss);
            }

            let i = ((y * w + x) * 4) as usize;
            bgra[i] = b.clamp(0.0, 255.0) as u8;
            bgra[i + 1] = g.clamp(0.0, 255.0) as u8;
            bgra[i + 2] = r.clamp(0.0, 255.0) as u8;
            bgra[i + 3] = 255;
        }
    }
    encode_jpeg_from_bgra(&bgra, w, h, None, w, h, super::JPEG_QUALITY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_jpeg_roundtrips_and_stays_compact() {
        let jpg = generate_sample_thumb_jpeg().expect("sample jpeg encode");
        assert_eq!(&jpg[..2], &[0xFF, 0xD8], "valid JPEG SOI header");
        assert!(
            jpg.len() < 12_000,
            "expected compact thumbnail (<12 KB), got {} B",
            jpg.len()
        );
        let decoded = decode_pbgra(&jpg).expect("decode jpeg");
        assert_eq!(decoded.width, super::super::THUMB_W);
        assert_eq!(decoded.height, super::super::THUMB_H);
        assert_eq!(decoded.pixels.len(), (decoded.width * decoded.height * 4) as usize);
    }

    #[test]
    fn crop_and_scale_produces_exact_target_dimensions() {
        let sw = 640u32;
        let sh = 360u32;
        let mut src = vec![0u8; (sw * sh * 4) as usize];
        for (i, px) in src.chunks_exact_mut(4).enumerate() {
            px[0] = (i % 251) as u8;
            px[1] = ((i / 7) % 251) as u8;
            px[2] = ((i / 31) % 251) as u8;
            px[3] = 255;
        }
        let jpg = encode_jpeg_from_bgra(
            &src,
            sw,
            sh,
            Some((80, 45, 480, 270)),
            super::super::THUMB_W,
            super::super::THUMB_H,
            super::super::JPEG_QUALITY,
        )
        .expect("crop+scale+encode");
        let dec = decode_pbgra(&jpg).expect("decode");
        assert_eq!((dec.width, dec.height), (super::super::THUMB_W, super::super::THUMB_H));
    }

    #[test]
    fn jpeg_quality_property_controls_output_size() {
        let w = super::super::THUMB_W;
        let h = super::super::THUMB_H;
        let mut src = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                src[i] = ((x * 7 + y * 13) & 255) as u8;
                src[i + 1] = ((x * 11 ^ y * 5) & 255) as u8;
                src[i + 2] = ((x * 3 + y * 17) & 255) as u8;
                src[i + 3] = 255;
            }
        }
        let low = encode_jpeg_from_bgra(&src, w, h, None, w, h, 0.25).unwrap();
        let mid = encode_jpeg_from_bgra(&src, w, h, None, w, h, super::super::JPEG_QUALITY).unwrap();
        let high = encode_jpeg_from_bgra(&src, w, h, None, w, h, 0.95).unwrap();
        assert!(
            low.len() < mid.len() && mid.len() < high.len(),
            "expected low ({}) < mid ({}) < high ({})",
            low.len(),
            mid.len(),
            high.len()
        );
    }
}
