//! H.264 in an MP4 by the system's own `AVAssetWriter`: what GitHub plays
//! in every browser. Nothing is installed and no permission is asked.

use std::path::Path;
use std::ptr::NonNull;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_core_foundation::CFRetained;
use objc2_core_media::CMTime;
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferCreate, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow,
    CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
    kCVPixelFormatType_32BGRA,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};

use super::{Frame, MAX_WIDTH};

/// Bits a second: text stays readable and four minutes fit in 10 MB.
const BIT_RATE: i64 = 300_000;
const TIMESCALE: i32 = 600;
/// `AVAssetWriterStatus`
const WRITING: isize = 1;
const COMPLETED: isize = 2;
const FINISH_WAIT: Duration = Duration::from_secs(15);

#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {
    static AVFileTypeMPEG4: &'static NSString;
    static AVMediaTypeVideo: &'static NSString;
    static AVVideoCodecKey: &'static NSString;
    static AVVideoCodecTypeH264: &'static NSString;
    static AVVideoWidthKey: &'static NSString;
    static AVVideoHeightKey: &'static NSString;
    static AVVideoCompressionPropertiesKey: &'static NSString;
    static AVVideoAverageBitRateKey: &'static NSString;
}

pub struct Encoder {
    writer: Retained<AnyObject>,
    input: Retained<AnyObject>,
    adaptor: Retained<AnyObject>,
    width: usize,
    height: usize,
    open: bool,
}

fn any<T: objc2::Message + AsRef<AnyObject>>(value: &T) -> &AnyObject {
    value.as_ref()
}

/// The video's size: the page's, no wider than `MAX_WIDTH`, and even, as
/// the format asks.
fn size(frame: &Frame) -> (usize, usize) {
    let scale = (MAX_WIDTH as f64 / frame.width as f64).min(1.0);
    let even = |side: usize| ((side as f64 * scale / 2.0).round() as usize * 2).max(2);
    (even(frame.width), even(frame.height))
}

impl Encoder {
    pub fn new(path: &Path, first: &Frame) -> Result<Self, String> {
        let (width, height) = size(first);
        let path = path.to_str().ok_or("the video's folder has no plain name")?;
        autoreleasepool(|_| unsafe {
            let url = NSURL::fileURLWithPath(&NSString::from_str(path));
            let none = std::ptr::null_mut::<*mut AnyObject>();
            let writer: Option<Retained<AnyObject>> = msg_send![
                class!(AVAssetWriter), assetWriterWithURL: &*url,
                fileType: AVFileTypeMPEG4, error: none
            ];
            let writer = writer.ok_or("the video could not be created")?;
            let rate = NSDictionary::<NSString, AnyObject>::from_slices(
                &[AVVideoAverageBitRateKey],
                &[any(&*NSNumber::new_i64(BIT_RATE))],
            );
            let settings = NSDictionary::<NSString, AnyObject>::from_slices(
                &[
                    AVVideoCodecKey,
                    AVVideoWidthKey,
                    AVVideoHeightKey,
                    AVVideoCompressionPropertiesKey,
                ],
                &[
                    any(AVVideoCodecTypeH264),
                    any(&*NSNumber::new_usize(width)),
                    any(&*NSNumber::new_usize(height)),
                    any(&*rate),
                ],
            );
            let input: Retained<AnyObject> = msg_send![
                class!(AVAssetWriterInput), assetWriterInputWithMediaType: AVMediaTypeVideo,
                outputSettings: &*settings
            ];
            let _: () = msg_send![&*input, setExpectsMediaDataInRealTime: true];
            let attributes = std::ptr::null::<AnyObject>();
            let adaptor: Retained<AnyObject> = msg_send![
                class!(AVAssetWriterInputPixelBufferAdaptor),
                assetWriterInputPixelBufferAdaptorWithAssetWriterInput: &*input,
                sourcePixelBufferAttributes: attributes
            ];
            let takes: bool = msg_send![&*writer, canAddInput: &*input];
            if !takes {
                return Err("this Mac does not write this video".to_string());
            }
            let _: () = msg_send![&*writer, addInput: &*input];
            let started: bool = msg_send![&*writer, startWriting];
            if !started {
                return Err("the video did not start".to_string());
            }
            let _: () = msg_send![&*writer, startSessionAtSourceTime: CMTime::new(0, TIMESCALE)];
            Ok(Self {
                writer,
                input,
                adaptor,
                width,
                height,
                open: true,
            })
        })
    }

    fn status(&self) -> isize {
        unsafe { msg_send![&*self.writer, status] }
    }

    pub fn add(&mut self, frame: &Frame, at: f64) -> Result<(), String> {
        let buffer = self.draw(frame)?;
        let asked = Instant::now();
        loop {
            if self.status() != WRITING {
                return Err("the video stopped being written".to_string());
            }
            let ready: bool = unsafe { msg_send![&*self.input, isReadyForMoreMediaData] };
            if ready {
                break;
            }
            if asked.elapsed() > Duration::from_secs(3) {
                return Err("the video is not being written in time".to_string());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let added: bool = autoreleasepool(|_| unsafe {
            let time = CMTime::with_seconds(at, TIMESCALE);
            msg_send![&*self.adaptor, appendPixelBuffer: &*buffer, withPresentationTime: time]
        });
        added
            .then_some(())
            .ok_or_else(|| "a frame of the video was not taken".to_string())
    }

    /// The frame in the video's size, whole, on white.
    fn draw(&self, frame: &Frame) -> Result<CFRetained<CVPixelBuffer>, String> {
        let failed = || "a frame of the video could not be drawn".to_string();
        let mut out: *mut CVPixelBuffer = std::ptr::null_mut();
        let made = unsafe {
            CVPixelBufferCreate(
                None,
                self.width,
                self.height,
                kCVPixelFormatType_32BGRA,
                None,
                NonNull::from(&mut out),
            )
        };
        let buffer = NonNull::new(out).filter(|_| made == 0).ok_or_else(failed)?;
        let buffer = unsafe { CFRetained::from_raw(buffer) };
        if unsafe { CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags(0)) } != 0 {
            return Err(failed());
        }
        let stride = CVPixelBufferGetBytesPerRow(&buffer);
        let base = CVPixelBufferGetBaseAddress(&buffer).cast::<u8>();
        if !base.is_null() && stride >= self.width * 4 {
            let pixels = unsafe { std::slice::from_raw_parts_mut(base, stride * self.height) };
            fit(frame, pixels, stride, self.width, self.height);
        }
        unsafe { CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags(0)) };
        if base.is_null() {
            return Err(failed());
        }
        Ok(buffer)
    }

    /// The last frame shows until `end`.
    pub fn finish(mut self, end: f64) -> Result<(), String> {
        let (done, wait) = mpsc::channel::<()>();
        let block = RcBlock::new(move || {
            let _ = done.send(());
        });
        unsafe {
            let end = CMTime::with_seconds(end, TIMESCALE);
            let _: () = msg_send![&*self.input, markAsFinished];
            let _: () = msg_send![&*self.writer, endSessionAtSourceTime: end];
            let _: () = msg_send![&*self.writer, finishWritingWithCompletionHandler: &*block];
        }
        self.open = false;
        let _ = wait.recv_timeout(FINISH_WAIT);
        (self.status() == COMPLETED)
            .then_some(())
            .ok_or_else(|| "the video could not be finished".to_string())
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        if self.open && self.status() == WRITING {
            let _: () = unsafe { msg_send![&*self.writer, cancelWriting] };
        }
    }
}

/// RGBA into BGRA, scaled down to fit and centered.
fn fit(frame: &Frame, out: &mut [u8], stride: usize, width: usize, height: usize) {
    out.fill(255);
    let scale = (width as f64 / frame.width as f64)
        .min(height as f64 / frame.height as f64)
        .min(1.0);
    let wide = ((frame.width as f64 * scale).round() as usize).clamp(1, width);
    let tall = ((frame.height as f64 * scale).round() as usize).clamp(1, height);
    let (left, top) = ((width - wide) / 2, (height - tall) / 2);
    for y in 0..tall {
        let from = (y * frame.height / tall).min(frame.height - 1) * frame.stride;
        let to = (top + y) * stride + left * 4;
        for x in 0..wide {
            let source = from + (x * frame.width / wide).min(frame.width - 1) * 4;
            let pixel = &frame.pixels[source..source + 4];
            out[to + x * 4..to + x * 4 + 4].copy_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
        }
    }
}
