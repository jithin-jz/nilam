//! Pictures: decoded by Windows, straight to the size they are shown at.
#![expect(unsafe_code, reason = "the Windows Imaging Component is COM")]

use std::path::Path;

use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Gdi::{HBITMAP, HPALETTE};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat32bppPBGRA, IWICBitmap,
    IWICBitmapFrameDecode, IWICBitmapSource, IWICImagingFactory, WICBitmapCacheOnLoad,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICBitmapTransformOptions, WICBitmapTransformRotate0, WICBitmapTransformRotate90,
    WICBitmapTransformRotate180, WICBitmapTransformRotate270, WICBitmapUseAlpha,
    WICDecodeMetadataCacheOnDemand, WICRect,
};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantToUInt32WithDefault};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::WindowsAndMessaging::HICON;
use windows::core::{HSTRING, Interface as _, Result, w};

/// A square of premultiplied BGRA pixels.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    side: u32,
    pixels: Vec<u8>,
}

impl Picture {
    pub fn side(&self) -> u32 {
        self.side
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }
}

pub enum Source<'a> {
    Bytes(&'a [u8]),
    File(&'a Path),
}

/// The middle of a picture, filling a square `side` pixels wide.
///
/// Decoding goes through a scaler, so a 12 megapixel photo never exists at full
/// size in memory. Slow for a large one all the same: not for the window thread.
pub fn square(source: &Source, side: u32) -> Result<Picture> {
    // SAFETY: the bytes outlive the decoder, which is gone when this returns;
    // everything else is passed by value or outlives its call.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = match source {
            Source::Bytes(bytes) => {
                let stream = factory.CreateStream()?;
                stream.InitializeFromMemory(bytes)?;
                factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?
            }
            Source::File(path) => factory.CreateDecoderFromFilename(
                &HSTRING::from(*path),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )?,
        };
        let frame = decoder.GetFrame(0)?;
        let is_jpeg = decoder.GetContainerFormat()? == GUID_ContainerFormatJpeg;
        // A JPEG can be decoded at a fraction of its size, which only works
        // while the scaler sits directly on it. Other formats may hold palette
        // indices, which cannot be averaged, so they are converted first.
        let (width, height) = covering(size(&frame.cast()?)?, side);
        let scaled = if is_jpeg {
            premultiplied(&factory, &scale(&factory, &frame.cast()?, width, height)?)?
        } else {
            scale(&factory, &premultiplied(&factory, &frame.cast()?)?, width, height)?
        };
        let middle = factory.CreateBitmapClipper()?;
        let part = |all: u32| i32::try_from((all - side) / 2).unwrap_or(0);
        let whole = i32::try_from(side).unwrap_or(0);
        middle.Initialize(
            &scaled,
            &WICRect {
                X: part(width),
                Y: part(height),
                Width: whole,
                Height: whole,
            },
        )?;
        // Turning reads the rows out of order, so it needs them all at hand.
        let upright = factory.CreateBitmapFlipRotator()?;
        let turn = if is_jpeg {
            orientation(&frame)
        } else {
            WICBitmapTransformRotate0
        };
        upright.Initialize(
            &factory.CreateBitmapFromSource(&middle, WICBitmapCacheOnLoad)?,
            turn,
        )?;

        let mut pixels = vec![0; side as usize * side as usize * 4];
        upright.CopyPixels(std::ptr::null(), side * 4, &mut pixels)?;
        Ok(Picture { side, pixels })
    }
}

/// An icon, shrunk to `side` pixels.
pub(super) fn from_icon(icon: HICON, side: u32) -> Result<Picture> {
    // SAFETY: the icon is the caller's and only read.
    whole(side, |factory| unsafe { factory.CreateBitmapFromHICON(icon) })
}

/// A square bitmap of the shell's, shrunk to `side` pixels. Its colours are not
/// yet multiplied with how solid they are.
pub(super) fn from_bitmap(bitmap: HBITMAP, side: u32) -> Result<Picture> {
    // SAFETY: as above; a bitmap of 32 bits has no palette.
    whole(side, |factory| unsafe {
        factory.CreateBitmapFromHBITMAP(bitmap, HPALETTE::default(), WICBitmapUseAlpha)
    })
}

fn whole(side: u32, load: impl FnOnce(&IWICImagingFactory) -> Result<IWICBitmap>) -> Result<Picture> {
    // SAFETY: plain calls; the pixels are as many as the scaler was told to make.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let source = premultiplied(&factory, &load(&factory)?.cast()?)?;
        let scaled = scale(&factory, &source, side, side)?;
        let mut pixels = vec![0; side as usize * side as usize * 4];
        scaled.CopyPixels(std::ptr::null(), side * 4, &mut pixels)?;
        Ok(Picture { side, pixels })
    }
}

fn size(source: &IWICBitmapSource) -> Result<(u32, u32)> {
    let (mut width, mut height) = (0, 0);
    // SAFETY: both are locals.
    unsafe { source.GetSize(&raw mut width, &raw mut height)? };
    Ok((width, height))
}

/// The size at which the shorter side is exactly `side`.
fn covering((width, height): (u32, u32), side: u32) -> (u32, u32) {
    let short = u64::from(width.min(height).max(1));
    let fit = |length: u32| {
        let scaled = (u64::from(length) * u64::from(side) + short / 2) / short;
        u32::try_from(scaled).unwrap_or(u32::MAX).max(side)
    };
    (fit(width), fit(height))
}

fn scale(
    factory: &IWICImagingFactory,
    source: &IWICBitmapSource,
    width: u32,
    height: u32,
) -> Result<IWICBitmapSource> {
    // SAFETY: plain calls on live objects.
    unsafe {
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(source, width, height, WICBitmapInterpolationModeFant)?;
        scaler.cast()
    }
}

fn premultiplied(factory: &IWICImagingFactory, source: &IWICBitmapSource) -> Result<IWICBitmapSource> {
    // SAFETY: as above; the format is a constant.
    unsafe {
        let converter = factory.CreateFormatConverter()?;
        converter.Initialize(
            source,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        converter.cast()
    }
}

/// Phone cameras store the picture as the sensor saw it, and which way was up beside it.
fn orientation(frame: &IWICBitmapFrameDecode) -> WICBitmapTransformOptions {
    let mut value = PROPVARIANT::default();
    // SAFETY: the value is a local that is cleared when dropped.
    let tag = unsafe {
        frame
            .GetMetadataQueryReader()
            .and_then(|metadata| metadata.GetMetadataByName(w!("System.Photo.Orientation"), &raw mut value))
            .map_or(1, |()| PropVariantToUInt32WithDefault(&raw const value, 1))
    };
    match tag {
        3 => WICBitmapTransformRotate180,
        6 => WICBitmapTransformRotate90,
        8 => WICBitmapTransformRotate270,
        _ => WICBitmapTransformRotate0,
    }
}
