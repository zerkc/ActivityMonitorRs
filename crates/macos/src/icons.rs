//! App icons as straight-alpha BGRA bitmaps, ready for GPUI's `RenderImage`.
//!
//! Source: `NSWorkspace.iconForFile:` on the bundle directory, rasterised into our own
//! premultiplied bitmap context of exactly `size_px` square, then un-premultiplied.

/// A square icon, `width * height * 4` bytes, BGRA, alpha straight (not premultiplied).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconBitmap {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

use std::ffi::c_void;
use std::path::Path;
use std::ptr;

use core_foundation::base::TCFType;
use core_foundation::string::CFString;
use objc2::encode::{Encode, Encoding, RefEncode};
use objc2::rc::autoreleasepool;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};

/// `CGRect` as Cocoa passes it by pointer or value.
#[repr(C)]
#[derive(Clone, Copy)]
struct CGRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

// SAFETY: the layout and type encoding match `CGRect` in CoreGraphics on 64-bit Apple platforms.
unsafe impl Encode for CGRect {
    const ENCODING: Encoding = Encoding::Struct(
        "CGRect",
        &[
            Encoding::Struct("CGPoint", &[Encoding::Double, Encoding::Double]),
            Encoding::Struct("CGSize", &[Encoding::Double, Encoding::Double]),
        ],
    );
}

// SAFETY: a `CGRect` may be passed by pointer, as `CGImageForProposedRect:` expects.
unsafe impl RefEncode for CGRect {
    const ENCODING_REF: Encoding = Encoding::Pointer(&<CGRect as Encode>::ENCODING);
}

/// Opaque `CGImageRef`, encoded as `^{CGImage=}` so Cocoa accepts it as a return type.
#[repr(transparent)]
#[derive(Clone, Copy)]
struct CGImageRef(*mut c_void);

// SAFETY: `CGImageRef` is a plain pointer; the encoding matches Cocoa's `CGImageRef`.
unsafe impl Encode for CGImageRef {
    const ENCODING: Encoding = Encoding::Pointer(&Encoding::Struct("CGImage", &[]));
}

/// `kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little`: bytes in memory are B, G, R, A.
const BGRA_PREMULTIPLIED: u32 = 2 | (2 << 12);

// AppKit provides `NSWorkspace` and `NSImage`; linking it makes the classes available.
#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
    fn CGColorSpaceRelease(space: *mut c_void);
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: *mut c_void,
        bitmap_info: u32,
    ) -> *mut c_void;
    fn CGContextDrawImage(context: *mut c_void, rect: CGRect, image: *mut c_void);
    fn CGContextRelease(context: *mut c_void);
}

/// Loads the icon of the bundle at `bundle_path`, drawn at `size_px` x `size_px`.
///
/// Returns `None` when `bundle_path` is not a directory, or when the system gives no image.
/// Creates its own autorelease pool and bitmap context, so it can run on any thread.
pub fn load_icon(bundle_path: &str, size_px: u32) -> Option<IconBitmap> {
    if size_px == 0 || !Path::new(bundle_path).is_dir() {
        return None;
    }
    let side = size_px as usize;
    let mut pixels = vec![0u8; side * side * 4];
    let drawn = autoreleasepool(|_| {
        // SAFETY: every receiver is a live Objective-C object or class returned by the system.
        // `CGImageForProposedRect:` and `iconForFile:` follow the naming convention for
        // autoreleased returns, so they need no release. The bitmap context and colour space are
        // created here and released here; `pixels` outlives the context.
        unsafe {
            let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
            let path = CFString::new(bundle_path);
            let image: *mut AnyObject =
                msg_send![workspace, iconForFile: path.as_concrete_TypeRef() as *mut AnyObject];
            if image.is_null() {
                return false;
            }
            let mut rect = CGRect {
                x: 0.,
                y: 0.,
                width: side as f64,
                height: side as f64,
            };
            let cg_image: CGImageRef = msg_send![
                image,
                CGImageForProposedRect: &mut rect,
                context: ptr::null_mut::<AnyObject>(),
                hints: ptr::null_mut::<AnyObject>()
            ];
            if cg_image.0.is_null() {
                return false;
            }
            let space = CGColorSpaceCreateDeviceRGB();
            let context = CGBitmapContextCreate(
                pixels.as_mut_ptr().cast(),
                side,
                side,
                8,
                side * 4,
                space,
                BGRA_PREMULTIPLIED,
            );
            if !context.is_null() {
                CGContextDrawImage(context, rect, cg_image.0);
                CGContextRelease(context);
            }
            CGColorSpaceRelease(space);
            !context.is_null()
        }
    });
    if !drawn {
        return None;
    }
    unpremultiply(&mut pixels);
    Some(IconBitmap {
        width: size_px,
        height: size_px,
        bgra: pixels,
    })
}

/// Converts premultiplied BGRA to straight alpha, which is what GPUI's `RenderImage` expects.
/// Without it, semi-transparent edges come out darker than the icon (a dark halo).
fn unpremultiply(bgra: &mut [u8]) {
    for px in bgra.as_chunks_mut::<4>().0 {
        let alpha = u32::from(px[3]);
        match alpha {
            0 => px.fill(0),
            255 => {}
            _ => {
                for channel in &mut px[..3] {
                    let value = (u32::from(*channel) * 255 + alpha / 2) / alpha;
                    *channel = value.min(255) as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finder_icon_has_the_requested_size_and_visible_pixels() {
        let icon =
            load_icon("/System/Library/CoreServices/Finder.app", 32).expect("Finder has an icon");
        assert_eq!((icon.width, icon.height), (32, 32));
        assert_eq!(icon.bgra.len(), 32 * 32 * 4);
        let visible = icon
            .bgra
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] > 0)
            .count();
        assert!(
            visible > 32 * 32 / 4,
            "only {visible} of 1024 pixels are visible"
        );
        // Finder's icon is blue: with BGRA order, blue (byte 0) must dominate red (byte 2).
        let blue_dominant = icon
            .bgra
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] == 255 && px[0] > px[2].saturating_add(40))
            .count();
        assert!(
            blue_dominant > 32 * 32 / 8,
            "channels look swapped: {blue_dominant}"
        );
    }

    #[test]
    fn a_nonexistent_bundle_gives_no_icon_and_does_not_crash() {
        assert_eq!(load_icon("/nonexistent/Missing.app", 32), None);
    }
}
