//! Records the game's monitor to an MP4 while a camera path plays.
//!
//! The picture is copied from the screen on its own thread and encoded to H.264
//! by Windows Media Foundation. There is no sound.
//!
//! While recording, the game and camera run at `RENDER_SPEED`, and the video is
//! timed to match. That gives the PC several times longer for every frame, so
//! the finished video keeps its frame rate even when the game could not.

use crate::raw_mouse::Rect;
use core::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How fast the world runs while recording: a quarter of normal.
pub const RENDER_SPEED: f32 = 0.25;

/// A size and frame rate offered in the menu. The width follows the monitor's shape.
pub struct Format {
    pub name: &'static str,
    height: i32,
    frames_per_second: u32,
}

pub const FORMATS: [Format; 5] = [
    Format { name: "1080p · 30 fps", height: 1080, frames_per_second: 30 },
    Format { name: "1080p · 60 fps", height: 1080, frames_per_second: 60 },
    Format { name: "1440p · 60 fps", height: 1440, frames_per_second: 60 },
    Format { name: "4K · 30 fps", height: 2160, frames_per_second: 30 },
    Format { name: "4K · 60 fps", height: 2160, frames_per_second: 60 },
];
/// Media Foundation counts time in units of 100 nanoseconds.
const TICKS_PER_SECOND: i64 = 10_000_000;
// The widest picture H.264 encoders reliably take.
const MAX_WIDTH: i32 = 3840;
const BITS_PER_SECOND_AT_1080P30: u64 = 40_000_000;
const MAX_BITS_PER_SECOND: u64 = 120_000_000;
// Real time, which is four times the length of the video.
const MAX_LENGTH: Duration = Duration::from_secs(25 * 60);

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

const fn media_guid(first: u32) -> Guid {
    Guid(first, 0x0000, 0x0010, [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71])
}

const MF_MT_MAJOR_TYPE: Guid = Guid(0x48eb_a18e, 0xf8c9, 0x4687, [0xbf, 0x11, 0x0a, 0x74, 0xc9, 0xf9, 0x6a, 0x8f]);
const MF_MT_SUBTYPE: Guid = Guid(0xf7e3_4c9a, 0x42e8, 0x4714, [0xb7, 0x4b, 0xcb, 0x29, 0xd7, 0x2c, 0x35, 0xe5]);
const MF_MT_AVG_BITRATE: Guid = Guid(0x2033_2624, 0xfb0d, 0x4d9e, [0xbd, 0x0d, 0xcb, 0xf6, 0x78, 0x6c, 0x10, 0x2e]);
const MF_MT_INTERLACE_MODE: Guid = Guid(0xe272_4bb8, 0xe676, 0x4806, [0xb4, 0xb2, 0xa8, 0xd6, 0xef, 0xb4, 0x4c, 0xcd]);
const MF_MT_FRAME_SIZE: Guid = Guid(0x1652_c33d, 0xd6b2, 0x4012, [0xb8, 0x34, 0x72, 0x03, 0x08, 0x49, 0xa3, 0x7d]);
const MF_MT_FRAME_RATE: Guid = Guid(0xc459_a2e8, 0x3d2c, 0x4e44, [0xb1, 0x32, 0xfe, 0xe5, 0x15, 0x6c, 0x7b, 0xb0]);
const MF_MT_PIXEL_ASPECT_RATIO: Guid = Guid(0xc637_6a1e, 0x8d0a, 0x4027, [0xbe, 0x45, 0x6d, 0x9a, 0x0a, 0xd3, 0x9b, 0xb6]);
const MF_MT_DEFAULT_STRIDE: Guid = Guid(0x644b_4e48, 0x1e02, 0x4516, [0xb0, 0xeb, 0xc0, 0x1c, 0xa9, 0xd4, 0x9a, 0xc6]);
const MF_MT_MPEG2_PROFILE: Guid = Guid(0xad76_a80b, 0x2d5c, 0x4e0b, [0xb3, 0x75, 0x64, 0xe5, 0x20, 0x13, 0x70, 0x36]);
const MF_ENABLE_HARDWARE: Guid = Guid(0xa634_a91c, 0x822b, 0x41b9, [0xa4, 0x94, 0x4d, 0xe4, 0x64, 0x36, 0x12, 0xb0]);
const H264_HIGH_PROFILE: u32 = 100;
const NEAREST_MONITOR: u32 = 2;
/// Per-monitor DPI awareness, version 2: sizes are in real pixels.
const REAL_PIXELS: isize = -4;
const MF_MEDIA_TYPE_VIDEO: Guid = media_guid(0x7364_6976);
const MF_VIDEO_FORMAT_H264: Guid = media_guid(0x3436_3248);
const MF_VIDEO_FORMAT_RGB32: Guid = media_guid(22);
const MF_VERSION: u32 = 0x0002_0070;
const PROGRESSIVE: u32 = 2;
const SOURCE_COPY: u32 = 0x00CC_0020;
const HALFTONE: i32 = 4;

#[repr(C)]
struct MonitorInfo {
    size: u32,
    monitor: Rect,
    work: Rect,
    flags: u32,
}

#[repr(C)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
struct BitmapHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    image_size: u32,
    pixels_per_metre: [i32; 2],
    colours: [u32; 2],
}

#[link(name = "user32")]
extern "system" {
    fn GetDC(window: *mut c_void) -> *mut c_void;
    fn ReleaseDC(window: *mut c_void, dc: *mut c_void) -> i32;
    fn MonitorFromWindow(window: *mut c_void, fallback: u32) -> *mut c_void;
    fn GetMonitorInfoW(monitor: *mut c_void, info: *mut MonitorInfo) -> i32;
    fn SetThreadDpiAwarenessContext(context: isize) -> isize;
    fn GetForegroundWindow() -> *mut c_void;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(dc: *mut c_void) -> *mut c_void;
    fn DeleteDC(dc: *mut c_void) -> i32;
    fn CreateDIBSection(
        dc: *mut c_void,
        header: *const BitmapHeader,
        usage: u32,
        bits: *mut *mut u8,
        section: *mut c_void,
        offset: u32,
    ) -> *mut c_void;
    fn SelectObject(dc: *mut c_void, object: *mut c_void) -> *mut c_void;
    fn DeleteObject(object: *mut c_void) -> i32;
    fn BitBlt(
        to: *mut c_void, x: i32, y: i32, width: i32, height: i32,
        from: *mut c_void, from_x: i32, from_y: i32,
        operation: u32,
    ) -> i32;
    fn StretchBlt(
        to: *mut c_void, x: i32, y: i32, width: i32, height: i32,
        from: *mut c_void, from_x: i32, from_y: i32, from_width: i32, from_height: i32,
        operation: u32,
    ) -> i32;
    fn SetStretchBltMode(dc: *mut c_void, mode: i32) -> i32;
    fn SetBrushOrgEx(dc: *mut c_void, x: i32, y: i32, previous: *mut Point) -> i32;
    fn GdiFlush() -> i32;
}

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, model: u32) -> i32;
    fn CoUninitialize();
}

#[link(name = "mfplat")]
extern "system" {
    fn MFStartup(version: u32, flags: u32) -> i32;
    fn MFShutdown() -> i32;
    fn MFCreateMediaType(media_type: *mut *mut c_void) -> i32;
    fn MFCreateMemoryBuffer(length: u32, buffer: *mut *mut c_void) -> i32;
    fn MFCreateSample(sample: *mut *mut c_void) -> i32;
    fn MFCreateAttributes(attributes: *mut *mut c_void, initial_size: u32) -> i32;
}

#[link(name = "mfreadwrite")]
extern "system" {
    fn MFCreateSinkWriterFromURL(
        url: *const u16,
        stream: *mut c_void,
        attributes: *mut c_void,
        writer: *mut *mut c_void,
    ) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetLocalTime(time: *mut [u16; 8]);
}

fn check(result: i32, what: &str) -> Result<(), String> {
    if result < 0 {
        Err(format!("{what} failed (0x{:08X})", result as u32))
    } else {
        Ok(())
    }
}

/// An owned COM object, released when dropped.
struct Com(*mut c_void);

impl Com {
    /// The function at `index` in the object's table of methods.
    ///
    /// # Safety
    /// `F` must be the signature of that method for this object's interface.
    unsafe fn method<F: Copy>(&self, index: usize) -> F {
        unsafe {
            let table = *(self.0 as *const *const *const c_void);
            core::mem::transmute_copy(&*table.add(index))
        }
    }

    fn created(create: impl FnOnce(*mut *mut c_void) -> i32, what: &str) -> Result<Self, String> {
        let mut object = core::ptr::null_mut();
        check(create(&mut object), what)?;
        if object.is_null() {
            return Err(format!("{what} returned nothing"));
        }
        Ok(Self(object))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        unsafe {
            let release: unsafe extern "system" fn(*mut c_void) -> u32 = self.method(2);
            release(self.0);
        }
    }
}

// Positions in IMFAttributes, which media types and samples build on.
const SET_UINT32: usize = 21;
const SET_UINT64: usize = 22;
const SET_GUID: usize = 24;

fn set_u32(object: &Com, key: &Guid, value: u32) -> Result<(), String> {
    unsafe {
        let set: unsafe extern "system" fn(*mut c_void, *const Guid, u32) -> i32 = object.method(SET_UINT32);
        check(set(object.0, key, value), "Setting a video option")
    }
}

fn set_pair(object: &Com, key: &Guid, high: u32, low: u32) -> Result<(), String> {
    unsafe {
        let set: unsafe extern "system" fn(*mut c_void, *const Guid, u64) -> i32 = object.method(SET_UINT64);
        check(set(object.0, key, (u64::from(high) << 32) | u64::from(low)), "Setting a video option")
    }
}

fn video_type(format: &Guid, width: u32, height: u32, frames_per_second: u32) -> Result<Com, String> {
    let media = Com::created(|out| unsafe { MFCreateMediaType(out) }, "Creating a video type")?;
    unsafe {
        let set: unsafe extern "system" fn(*mut c_void, *const Guid, *const Guid) -> i32 = media.method(SET_GUID);
        check(set(media.0, &MF_MT_MAJOR_TYPE, &MF_MEDIA_TYPE_VIDEO), "Setting the media type")?;
        check(set(media.0, &MF_MT_SUBTYPE, format), "Setting the video format")?;
    }
    set_u32(&media, &MF_MT_INTERLACE_MODE, PROGRESSIVE)?;
    set_pair(&media, &MF_MT_FRAME_SIZE, width, height)?;
    set_pair(&media, &MF_MT_FRAME_RATE, frames_per_second, 1)?;
    set_pair(&media, &MF_MT_PIXEL_ASPECT_RATIO, 1, 1)?;
    Ok(media)
}

/// An MP4 being written. Frames are 32-bit BGRX, bottom row first.
/// Media Foundation must be running on this thread for as long as this lives.
struct Mp4 {
    writer: Com,
    stream: u32,
    frame_bytes: u32,
    frames_per_second: u32,
    /// Whether the sharper settings were accepted.
    best: bool,
}

impl Mp4 {
    /// Tries the graphics card's encoder and the sharper H.264 profile first,
    /// then plain settings for machines that refuse them.
    fn create(file: &Path, width: u32, height: u32, fps: u32) -> Result<Self, String> {
        Self::open(file, width, height, fps, true).or_else(|_| {
            let _ = std::fs::remove_file(file);
            Self::open(file, width, height, fps, false)
        })
    }

    fn open(file: &Path, width: u32, height: u32, fps: u32, best: bool) -> Result<Self, String> {
        let attributes = Com::created(|out| unsafe { MFCreateAttributes(out, 1) }, "Creating video options")?;
        set_u32(&attributes, &MF_ENABLE_HARDWARE, u32::from(best))?;
        let url: Vec<u16> = file.to_string_lossy().encode_utf16().chain(Some(0)).collect();
        let writer = Com::created(
            |out| unsafe {
                MFCreateSinkWriterFromURL(url.as_ptr(), core::ptr::null_mut(), attributes.0, out)
            },
            "Creating the video file",
        )?;

        let output = video_type(&MF_VIDEO_FORMAT_H264, width, height, fps)?;
        let pixels = u64::from(width) * u64::from(height);
        // Twice the frames need about half as many bits again.
        let at_30 = BITS_PER_SECOND_AT_1080P30 * pixels / (1920 * 1080);
        let bitrate = (at_30 * u64::from(fps + 30) / 60).clamp(4_000_000, MAX_BITS_PER_SECOND);
        set_u32(&output, &MF_MT_AVG_BITRATE, bitrate as u32)?;
        if best {
            set_u32(&output, &MF_MT_MPEG2_PROFILE, H264_HIGH_PROFILE)?;
        }
        let input = video_type(&MF_VIDEO_FORMAT_RGB32, width, height, fps)?;
        // A negative stride says the bottom row comes first.
        set_u32(&input, &MF_MT_DEFAULT_STRIDE, (-(width as i32 * 4)) as u32)?;

        let mut stream = 0u32;
        unsafe {
            let add: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut u32) -> i32 = writer.method(3);
            check(add(writer.0, output.0, &mut stream), "Starting the H.264 encoder")?;
            let set_input: unsafe extern "system" fn(*mut c_void, u32, *mut c_void, *mut c_void) -> i32 =
                writer.method(4);
            check(set_input(writer.0, stream, input.0, core::ptr::null_mut()), "Setting the picture format")?;
            let begin: unsafe extern "system" fn(*mut c_void) -> i32 = writer.method(5);
            check(begin(writer.0), "Starting the video")?;
        }
        Ok(Self { writer, stream, frame_bytes: width * height * 4, frames_per_second: fps, best })
    }

    fn write(&mut self, frame: &[u8], time: i64) -> Result<(), String> {
        if frame.len() != self.frame_bytes as usize {
            return Err("Wrong frame size".to_owned());
        }
        let length = self.frame_bytes;
        let buffer = Com::created(|out| unsafe { MFCreateMemoryBuffer(length, out) }, "Creating a frame")?;
        unsafe {
            let lock: unsafe extern "system" fn(*mut c_void, *mut *mut u8, *mut u32, *mut u32) -> i32 =
                buffer.method(3);
            let mut data = core::ptr::null_mut();
            check(lock(buffer.0, &mut data, core::ptr::null_mut(), core::ptr::null_mut()), "Locking a frame")?;
            core::ptr::copy_nonoverlapping(frame.as_ptr(), data, frame.len());
            let unlock: unsafe extern "system" fn(*mut c_void) -> i32 = buffer.method(4);
            check(unlock(buffer.0), "Unlocking a frame")?;
            let set_length: unsafe extern "system" fn(*mut c_void, u32) -> i32 = buffer.method(6);
            check(set_length(buffer.0, length), "Sizing a frame")?;
        }

        let sample = Com::created(|out| unsafe { MFCreateSample(out) }, "Creating a sample")?;
        unsafe {
            let add: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32 = sample.method(42);
            check(add(sample.0, buffer.0), "Adding a frame")?;
            let set_time: unsafe extern "system" fn(*mut c_void, i64) -> i32 = sample.method(36);
            check(set_time(sample.0, time), "Timing a frame")?;
            let set_duration: unsafe extern "system" fn(*mut c_void, i64) -> i32 = sample.method(38);
            check(set_duration(sample.0, TICKS_PER_SECOND / i64::from(self.frames_per_second)), "Timing a frame")?;
            let write: unsafe extern "system" fn(*mut c_void, u32, *mut c_void) -> i32 = self.writer.method(6);
            check(write(self.writer.0, self.stream, sample.0), "Writing a frame")
        }
    }

    /// Without this the file cannot be played.
    fn finish(self) -> Result<(), String> {
        unsafe {
            let finalize: unsafe extern "system" fn(*mut c_void) -> i32 = self.writer.method(11);
            check(finalize(self.writer.0), "Finishing the video")
        }
    }
}

/// COM and Media Foundation for the current thread.
struct Media;

impl Media {
    fn start() -> Result<Self, String> {
        unsafe {
            check(CoInitializeEx(core::ptr::null_mut(), 0), "Starting COM")?;
            if let Err(error) = check(MFStartup(MF_VERSION, 0), "Starting Media Foundation") {
                CoUninitialize();
                return Err(error);
            }
        }
        Ok(Self)
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        unsafe {
            MFShutdown();
            CoUninitialize();
        }
    }
}

/// Copies the monitor the game is on into a buffer.
struct Grabber {
    window: *mut c_void,
    screen: *mut c_void,
    memory: *mut c_void,
    bitmap: *mut c_void,
    previous: *mut c_void,
    bits: *mut u8,
    width: i32,
    height: i32,
}

/// The video's size: the chosen height in the monitor's shape, even both ways.
/// Never larger than the monitor, since enlarging only blurs and blocks.
fn video_size(width: i32, height: i32, target_height: i32) -> (i32, i32) {
    let scale = (f64::from(target_height.min(height)) / f64::from(height.max(1)))
        .min(f64::from(MAX_WIDTH) / f64::from(width.max(1)));
    let even = |side: i32| ((f64::from(side) * scale).round() as i32 / 2 * 2).max(2);
    (even(width), even(height))
}

/// Where the monitor showing the window is, and its size.
fn monitor_area(window: *mut c_void) -> Option<(Point, i32, i32)> {
    let empty = || Rect { left: 0, top: 0, right: 0, bottom: 0 };
    let mut info = MonitorInfo {
        size: core::mem::size_of::<MonitorInfo>() as u32,
        monitor: empty(),
        work: empty(),
        flags: 0,
    };
    let found = !window.is_null()
        && unsafe { GetMonitorInfoW(MonitorFromWindow(window, NEAREST_MONITOR), &mut info) != 0 };
    let area = info.monitor;
    let (width, height) = (area.right - area.left, area.bottom - area.top);
    (found && width > 1 && height > 1).then_some((Point { x: area.left, y: area.top }, width, height))
}

impl Grabber {
    fn new(window: *mut c_void, target_height: i32) -> Result<Self, String> {
        let (_, screen_width, screen_height) = monitor_area(window).ok_or("The game's monitor was not found")?;
        let (width, height) = video_size(screen_width, screen_height, target_height);
        let mut grabber = Self {
            window,
            screen: core::ptr::null_mut(),
            memory: core::ptr::null_mut(),
            bitmap: core::ptr::null_mut(),
            previous: core::ptr::null_mut(),
            bits: core::ptr::null_mut(),
            width,
            height,
        };
        let header = BitmapHeader {
            size: core::mem::size_of::<BitmapHeader>() as u32,
            width,
            // Positive height: bottom row first.
            height,
            planes: 1,
            bit_count: 32,
            compression: 0,
            image_size: 0,
            pixels_per_metre: [0; 2],
            colours: [0; 2],
        };
        unsafe {
            grabber.screen = GetDC(core::ptr::null_mut());
            grabber.memory = CreateCompatibleDC(grabber.screen);
            grabber.bitmap =
                CreateDIBSection(grabber.screen, &header, 0, &mut grabber.bits, core::ptr::null_mut(), 0);
            if grabber.memory.is_null() || grabber.bitmap.is_null() || grabber.bits.is_null() {
                return Err("Could not prepare the screen copy".to_owned());
            }
            grabber.previous = SelectObject(grabber.memory, grabber.bitmap);
        }
        Ok(grabber)
    }

    /// `None` while the game is not in front, so other programs are never recorded.
    fn grab(&mut self) -> Option<&[u8]> {
        if unsafe { GetForegroundWindow() } != self.window {
            return None;
        }
        let (origin, width, height) = monitor_area(self.window)?;
        let copied = unsafe {
            let copied = if (width, height) == (self.width, self.height) {
                // A straight copy, much cheaper than going through the scaler.
                BitBlt(self.memory, 0, 0, width, height, self.screen, origin.x, origin.y, SOURCE_COPY)
            } else {
                // Only ever shrinking, so average the pixels.
                SetStretchBltMode(self.memory, HALFTONE);
                SetBrushOrgEx(self.memory, 0, 0, core::ptr::null_mut());
                StretchBlt(
                    self.memory, 0, 0, self.width, self.height,
                    self.screen, origin.x, origin.y, width, height,
                    SOURCE_COPY,
                )
            };
            GdiFlush();
            copied
        };
        let length = self.width as usize * self.height as usize * 4;
        (copied != 0).then(|| unsafe { core::slice::from_raw_parts(self.bits, length) })
    }
}

impl Drop for Grabber {
    fn drop(&mut self) {
        unsafe {
            if !self.previous.is_null() {
                SelectObject(self.memory, self.previous);
            }
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap);
            }
            if !self.memory.is_null() {
                DeleteDC(self.memory);
            }
            if !self.screen.is_null() {
                ReleaseDC(core::ptr::null_mut(), self.screen);
            }
        }
    }
}

/// The start of a 32-bit BMP holding rows bottom first, as `Grabber` has them.
fn bmp_header(width: i32, height: i32) -> Vec<u8> {
    let pixels = width as u32 * height as u32 * 4;
    let mut header = b"BM".to_vec();
    for value in [54 + pixels, 0, 54, 40, width as u32, height as u32] {
        header.extend_from_slice(&value.to_le_bytes());
    }
    header.extend_from_slice(&1u16.to_le_bytes());
    header.extend_from_slice(&32u16.to_le_bytes());
    header.resize(54, 0);
    header
}

/// Saves one captured frame untouched by the encoder, to compare with the video.
fn save_still(file: &Path, width: i32, height: i32, pixels: &[u8]) {
    let mut bytes = bmp_header(width, height);
    bytes.extend_from_slice(pixels);
    let _ = std::fs::write(file.with_extension("bmp"), bytes);
}

/// A file name made from the local time.
pub fn file_name(extension: &str) -> String {
    let mut time = [0u16; 8];
    unsafe { GetLocalTime(&mut time) };
    stamped(time, extension)
}

fn stamped(time: [u16; 8], extension: &str) -> String {
    // SYSTEMTIME: year, month, weekday, day, hour, minute, second, millisecond.
    let [year, month, _, day, hour, minute, second, _] = time;
    format!("scarlett_{year}-{month:02}-{day:02}_{hour:02}-{minute:02}-{second:02}.{extension}")
}

fn new_file() -> Result<PathBuf, String> {
    let home = std::env::var_os("USERPROFILE").ok_or("USERPROFILE is not set")?;
    let folder = PathBuf::from(home).join("Videos").join("Scarlett");
    std::fs::create_dir_all(&folder).map_err(|error| format!("Could not create the video folder: {error}"))?;
    Ok(folder.join(file_name("mp4")))
}

/// A finished video.
pub struct Video {
    pub file: PathBuf,
    /// Size and frame count, for the log.
    pub details: String,
}

fn record(
    window: *mut c_void,
    format: &Format,
    stop: &AtomicBool,
    clock: &Mutex<Option<Instant>>,
) -> Result<Video, String> {
    // Without this, display scaling can report a smaller screen than there is.
    unsafe { SetThreadDpiAwarenessContext(REAL_PIXELS) };
    // Dropped last, after everything that uses it.
    let _media = Media::start()?;
    let mut grabber = Grabber::new(window, format.height)?;
    let file = new_file()?;
    let mut video = Mp4::create(
        &file,
        grabber.width as u32,
        grabber.height as u32,
        format.frames_per_second,
    )?;

    // Real time between frames; the world only moves a quarter as far in it.
    let frame_length = Duration::from_secs_f32(1.0 / (format.frames_per_second as f32 * RENDER_SPEED));
    // The camera waits for this, so the path and the video start together.
    let started = Instant::now();
    *lock(clock) = Some(started);
    let mut next = started;
    let mut frames = 0u32;
    while !stop.load(Ordering::Acquire) && started.elapsed() < MAX_LENGTH {
        let time = (started.elapsed().as_secs_f64() * f64::from(RENDER_SPEED) * TICKS_PER_SECOND as f64) as i64;
        let (width, height) = (grabber.width, grabber.height);
        if let Some(frame) = grabber.grab() {
            if frames == 0 {
                save_still(&file, width, height, frame);
            }
            if let Err(error) = video.write(frame, time) {
                drop(video);
                let _ = std::fs::remove_file(&file);
                return Err(error);
            }
            frames += 1;
        }
        // If copying fell behind, carry on from now instead of rushing.
        next = (next + frame_length).max(Instant::now());
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    if frames == 0 {
        drop(video);
        let _ = std::fs::remove_file(&file);
        return Err("No frames were captured".to_owned());
    }
    let encoder = if video.best { "high quality" } else { "basic" };
    if let Err(error) = video.finish() {
        // An unfinished MP4 cannot be played.
        let _ = std::fs::remove_file(&file);
        return Err(error);
    }
    let seconds = started.elapsed().as_secs_f32() * RENDER_SPEED;
    let megabits = std::fs::metadata(&file).map_or(0.0, |data| data.len() as f32 * 8.0 / 1e6 / seconds.max(0.1));
    let screen = monitor_area(window).map_or((0, 0), |(_, width, height)| (width, height));
    let details = format!(
        "{}x{} at {} fps from a {}x{} monitor, {frames} frames for {seconds:.1} s of video, {megabits:.0} Mbit/s, {encoder} encoder settings",
        grabber.width,
        grabber.height,
        format.frames_per_second,
        screen.0,
        screen.1
    );
    Ok(Video { file, details })
}

struct Job {
    stop: Arc<AtomicBool>,
    /// When the first frame was due; empty while the encoder is starting.
    clock: Arc<Mutex<Option<Instant>>>,
    result: Arc<Mutex<Option<Result<Video, String>>>>,
}

static JOB: Mutex<Option<Job>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Clone, Copy, PartialEq)]
pub enum Phase {
    /// Not recording.
    Idle,
    /// The encoder is being set up.
    Starting,
    /// Frames are being captured; this many seconds of video so far.
    Capturing(f32),
}

pub fn phase() -> Phase {
    let job = lock(&JOB);
    match job.as_ref() {
        Some(job) if !job.stop.load(Ordering::Acquire) && lock(&job.result).is_none() => {
            lock(&job.clock).map_or(Phase::Starting, |started| {
                Phase::Capturing(started.elapsed().as_secs_f32() * RENDER_SPEED)
            })
        }
        _ => Phase::Idle,
    }
}

/// Starts recording `window` in `FORMATS[format]`. The outcome arrives through
/// `take_result`.
pub fn start(window: *mut c_void, format: usize) -> Result<(), String> {
    let format = FORMATS.get(format).ok_or("Unknown video format")?;
    let mut job = lock(&JOB);
    if job.is_some() {
        return Err("Still saving the last video".to_owned());
    }
    let stop = Arc::new(AtomicBool::new(false));
    let result = Arc::new(Mutex::new(None));
    let clock = Arc::new(Mutex::new(None));
    let (stop_flag, outcome, start_clock) = (stop.clone(), result.clone(), clock.clone());
    let window = window as usize;
    std::thread::Builder::new()
        .name("scarlett-recorder".to_owned())
        .spawn(move || {
            let recorded = std::panic::catch_unwind(|| record(window as *mut c_void, format, &stop_flag, &start_clock))
                .unwrap_or_else(|_| Err("The recorder stopped unexpectedly".to_owned()));
            *lock(&outcome) = Some(recorded);
        })
        .map_err(|error| format!("Could not start recording: {error}"))?;
    *job = Some(Job { stop, clock, result });
    Ok(())
}

/// Asks the recording to end. It is saved in the background.
pub fn stop() {
    if let Some(job) = lock(&JOB).as_ref() {
        job.stop.store(true, Ordering::Release);
    }
}

/// The saved file or the reason it failed, once, when a recording has ended.
pub fn take_result() -> Option<Result<Video, String>> {
    let mut job = lock(&JOB);
    let result = lock(&job.as_ref()?.result).take()?;
    *job = None;
    Some(result)
}

/// Stops and waits for the file to be finished, for when the plugin is about to
/// be unloaded. Gives up after a few seconds rather than hang the game.
pub fn shutdown() {
    stop();
    let started = Instant::now();
    while lock(&JOB).is_some() && started.elapsed() < Duration::from_secs(5) {
        if take_result().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_size_follows_the_monitor_shape() {
        assert_eq!(video_size(1920, 1080, 1080), (1920, 1080));
        assert_eq!(video_size(1920, 1080, 2160), (1920, 1080));
        assert_eq!(video_size(2560, 1440, 1080), (1920, 1080));
        assert_eq!(video_size(3440, 1440, 1440), (3440, 1440));
        assert_eq!(video_size(5120, 1440, 2160), (3840, 1080));
        let header = bmp_header(2, 2);
        assert_eq!((&header[..2], header.len(), header[2]), (&b"BM"[..], 54, 70));
        assert_eq!(stamped([2026, 3, 0, 4, 5, 6, 7, 0], "mp4"), "scarlett_2026-03-04_05-06-07.mp4");
    }

    /// Runs the real Windows encoder, so only on Windows.
    #[cfg(windows)]
    #[test]
    fn writes_a_playable_mp4_up_to_4k() {
        for (width, height, fps) in [(640, 360, 30), (2560, 1440, 60), (3840, 2160, 60)] {
            let file = std::env::temp_dir().join(format!("scarlett-test-{}-{width}.mp4", std::process::id()));
            {
                let _media = Media::start().expect("Media Foundation");
                let mut video = Mp4::create(&file, width, height, fps).expect("an H.264 writer");
                let mut frame = vec![0u8; (width * height * 4) as usize];
                for index in 0..10i64 {
                    frame.fill((index * 25) as u8);
                    video
                        .write(&frame, index * TICKS_PER_SECOND / i64::from(fps))
                        .expect("a frame");
                }
                video.finish().expect("a finished file");
            }
            let bytes = std::fs::read(&file).expect("the video file");
            let _ = std::fs::remove_file(&file);
            let has = |tag: &[u8]| bytes.windows(4).any(|window| window == tag);
            // The file type, the index written on finishing, and an H.264 track.
            assert!(has(b"ftyp") && has(b"moov") && has(b"avc1"), "{width}x{height}");
        }
    }
}
