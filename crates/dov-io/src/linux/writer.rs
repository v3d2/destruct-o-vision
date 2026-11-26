use super::{Pipeline, error, init};
use crate::writer::{Codec, Fill};
use gst::prelude::*;
use gstreamer as gst;
use gstreamer_app as app;
use std::path::Path;
use std::time::{Duration, Instant};

pub(crate) struct Encoder {
    pipeline: Pipeline,
    source: app::AppSrc,
    width: usize,
    height: usize,
    duration: gst::ClockTime,
    last: Option<gst::ClockTime>,
    failure: Option<String>,
}

impl Encoder {
    pub(crate) fn open(path: &Path, width: u32, height: u32, fps: f64, codec: Codec) -> Result<Self, String> {
        init()?;
        if width == 0
            || height == 0
            || !width.is_multiple_of(2)
            || !height.is_multiple_of(2)
            || !fps.is_finite()
            || fps <= 0.0
            || (1.0 / fps) >= gst::ClockTime::MAX.seconds_f64()
            || width > i32::MAX as u32
            || height > i32::MAX as u32
        {
            return Err("recording needs even, positive dimensions and a positive framerate".into());
        }
        if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        // Hardware is opt-in; availability includes opening the actual device, not
        // merely finding a factory. Probe with a real frame before opening the file.
        let hardware = std::env::var("DOV_VIDEO_ENCODER").is_ok_and(|s| s == "nvidia");
        let candidates: &[&str] = match codec {
            Codec::H264 if hardware => &[
                "nvh264enc",
                "nvautogpuh264enc",
                "x264enc",
                "openh264enc",
                "avenc_h264",
            ],
            Codec::H264 => &["x264enc", "openh264enc", "avenc_h264"],
            Codec::ProRes => &["avenc_prores_ks", "avenc_prores"],
        };
        let rate = gst::Fraction::approximate_f64(fps).ok_or("invalid recording framerate")?;
        let caps = gst::Caps::builder("video/x-raw")
            .field("format", "BGRA")
            .field("width", width as i32)
            .field("height", height as i32)
            .field("framerate", rate)
            .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
            .build();
        let mut failures = Vec::new();
        for &name in candidates {
            if gst::ElementFactory::find(name).is_none() {
                continue;
            }
            if let Err(e) = probe(name, &caps, width, height, fps) {
                failures.push(format!("{name}: {e}"));
                continue;
            }
            match Self::build(path, width, height, fps, codec, name, &caps) {
                Ok(encoder) => {
                    log::info!("movie: recording with {name}");
                    return Ok(encoder);
                }
                Err(e) => failures.push(format!("{name}: {e}")),
            }
        }
        Err(format!(
            "no usable {codec:?} encoder; install GStreamer ugly/libav plugins. {}",
            failures.join("; ")
        ))
    }

    fn build(
        path: &Path,
        width: u32,
        height: u32,
        fps: f64,
        codec: Codec,
        name: &str,
        caps: &gst::Caps,
    ) -> Result<Self, String> {
        let pipeline = Pipeline(gst::Pipeline::new());
        let source = app::AppSrc::builder()
            .caps(caps)
            .format(gst::Format::Time)
            .is_live(false)
            .block(false)
            .max_buffers(4)
            .max_bytes(0)
            .build();
        let convert = gst::ElementFactory::make("videoconvert")
            .build()
            .map_err(|e| e.to_string())?;
        let encoder = make_encoder(name, width, height, fps)?;
        let filter = gst::ElementFactory::make("capsfilter")
            .property(
                "caps",
                gst::Caps::builder("video/x-raw")
                    .field(
                        "format",
                        if codec == Codec::ProRes {
                            "I422_10LE"
                        } else {
                            "I420"
                        },
                    )
                    .field("colorimetry", "bt709")
                    .build(),
            )
            .build()
            .map_err(|e| e.to_string())?;
        let mux = gst::ElementFactory::make(if codec == Codec::H264 { "mp4mux" } else { "qtmux" })
            .build()
            .map_err(|e| e.to_string())?;
        let sink = gst::ElementFactory::make("filesink")
            .property("location", path.to_str().ok_or("output path is not UTF-8")?)
            .build()
            .map_err(|e| e.to_string())?;
        let mut elements: Vec<gst::Element> = vec![source.clone().upcast(), convert, filter, encoder];
        if codec == Codec::H264 {
            elements.push(
                gst::ElementFactory::make("h264parse")
                    .build()
                    .map_err(|e| e.to_string())?,
            );
        }
        elements.extend([mux, sink]);
        pipeline.0.add_many(&elements).map_err(|e| e.to_string())?;
        gst::Element::link_many(&elements).map_err(|e| e.to_string())?;
        pipeline
            .0
            .set_state(gst::State::Playing)
            .map_err(|e| e.to_string())?;
        Ok(Self {
            pipeline,
            source,
            width: width as usize,
            height: height as usize,
            duration: gst::ClockTime::from_seconds_f64(1.0 / fps),
            last: None,
            failure: None,
        })
    }

    pub(crate) fn append(&mut self, time: f64, fill: Fill) -> bool {
        if self.failure.is_some()
            || !time.is_finite()
            || time < 0.0
            || time >= gst::ClockTime::MAX.seconds_f64()
        {
            return false;
        }
        let pts = gst::ClockTime::from_seconds_f64(time);
        if self.last.is_some_and(|last| pts <= last) {
            return false;
        }
        let start = Instant::now();
        while self.source.current_level_buffers() >= 4 {
            if let Some(e) = error(&self.pipeline.0) {
                self.failure = Some(e);
                return false;
            }
            if start.elapsed() > Duration::from_millis(100) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        if let Some(e) = error(&self.pipeline.0) {
            self.failure = Some(e);
            return false;
        }
        let Some(size) = self.width.checked_mul(self.height).and_then(|n| n.checked_mul(4)) else {
            return false;
        };
        let Ok(mut buffer) = gst::Buffer::with_size(size) else {
            return false;
        };
        {
            let buffer = buffer.get_mut().unwrap();
            buffer.set_pts(pts);
            buffer.set_duration(self.duration);
            let Ok(mut map) = buffer.map_writable() else {
                return false;
            };
            fill(map.as_mut_slice(), self.width * 4);
        }
        match self.source.push_buffer(buffer) {
            Ok(_) => {
                self.last = Some(pts);
                true
            }
            Err(e) => {
                self.failure = Some(format!("recording failed: {e}"));
                false
            }
        }
    }

    pub(crate) fn finish(self) -> Result<(), String> {
        if let Some(e) = &self.failure {
            return Err(e.clone());
        }
        self.source.end_of_stream().map_err(|e| e.to_string())?;
        let bus = self.pipeline.0.bus().ok_or("recording has no bus")?;
        match bus.timed_pop_filtered(
            gst::ClockTime::from_seconds(30),
            &[gst::MessageType::Eos, gst::MessageType::Error],
        ) {
            Some(m) => match m.view() {
                gst::MessageView::Eos(_) => Ok(()),
                gst::MessageView::Error(e) => Err(e.error().to_string()),
                _ => unreachable!(),
            },
            None => Err("timed out finalizing the movie".into()),
        }
    }
}

fn make_encoder(name: &str, width: u32, height: u32, fps: f64) -> Result<gst::Element, String> {
    // Match the macOS recording budget. In x264 quality mode, bitrate still
    // imposes a VBV ceiling; its 2048 kbit/s default destroys noisy rack output.
    let bits = (f64::from(width) * f64::from(height) * fps * 0.45)
        .ceil()
        .clamp(128_000.0, f64::from(i32::MAX)) as u32;
    let encoder = gst::ElementFactory::make(name)
        .build()
        .map_err(|e| e.to_string())?;
    if name == "x264enc" {
        encoder.set_property_from_str("tune", "zerolatency");
        encoder.set_property_from_str("speed-preset", "veryfast");
        encoder.set_property("quantizer", 18u32);
        encoder.set_property("bitrate", bits.div_ceil(1000).min(2_048_000));
        encoder.set_property_from_str("pass", "qual");
    } else if name == "openh264enc" {
        encoder.set_property("bitrate", bits);
        encoder.set_property("max-bitrate", bits);
    } else if name == "avenc_h264" {
        encoder.set_property("bitrate", bits as i32);
    } else if name.starts_with("avenc_prores") {
        if name == "avenc_prores_ks" {
            encoder.set_property_from_str("profile", "standard");
        }
        // gst-libav defaults to one encoder thread, too slow for live HD
        // ProRes. Let libav distribute encoding across the available CPUs.
        encoder.set_property_from_str("threads", "auto");
    } else if name.starts_with("nv") {
        encoder.set_property("bitrate", bits.div_ceil(1000));
        if encoder.find_property("zerolatency").is_some() {
            encoder.set_property("zerolatency", true);
        }
    }
    Ok(encoder)
}

fn probe(name: &str, caps: &gst::Caps, width: u32, height: u32, fps: f64) -> Result<(), String> {
    let pipeline = Pipeline(gst::Pipeline::new());
    let src = app::AppSrc::builder()
        .caps(caps)
        .format(gst::Format::Time)
        .build();
    let convert = gst::ElementFactory::make("videoconvert")
        .build()
        .map_err(|e| e.to_string())?;
    let encoder = make_encoder(name, width, height, fps)?;
    let sink = gst::ElementFactory::make("fakesink")
        .build()
        .map_err(|e| e.to_string())?;
    pipeline
        .0
        .add_many([src.upcast_ref(), &convert, &encoder, &sink])
        .map_err(|e| e.to_string())?;
    gst::Element::link_many([src.upcast_ref(), &convert, &encoder, &sink]).map_err(|e| e.to_string())?;
    pipeline
        .0
        .set_state(gst::State::Playing)
        .map_err(|e| e.to_string())?;
    let size = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or("recording dimensions overflow")?;
    let mut buffer = gst::Buffer::with_size(size).map_err(|e| e.to_string())?;
    buffer.get_mut().unwrap().set_pts(gst::ClockTime::ZERO);
    buffer
        .get_mut()
        .unwrap()
        .map_writable()
        .map_err(|e| e.to_string())?
        .as_mut_slice()
        .fill(0);
    src.push_buffer(buffer).map_err(|e| e.to_string())?;
    src.end_of_stream().map_err(|e| e.to_string())?;
    let bus = pipeline.0.bus().ok_or("encoder has no bus")?;
    match bus.timed_pop_filtered(
        gst::ClockTime::from_seconds(5),
        &[gst::MessageType::Eos, gst::MessageType::Error],
    ) {
        Some(m) if matches!(m.view(), gst::MessageView::Eos(_)) => Ok(()),
        Some(m) => Err(format!("encoder probe failed: {:?}", m.view())),
        None => Err("encoder probe timed out".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::movie::Decode;

    // Fine moving monochrome detail makes a low bitrate ceiling visible without
    // conflating compression loss with the intentional 4:2:0 chroma conversion.
    fn detail(x: usize, y: usize, frame: usize) -> u8 {
        let mut n = ((x + frame * 4) / 4) as u32
            ^ (y as u32 / 4).wrapping_mul(0x9e3779b9)
            ^ (frame as u32).wrapping_mul(0x27d4eb2d);
        n ^= n >> 16;
        n = n.wrapping_mul(0x85ebca6b);
        n ^= n >> 13;
        48 + (n % 160) as u8
    }

    #[test]
    fn h264_preserves_moving_fine_detail() {
        let path = std::env::temp_dir().join(format!("dov-detail-{}.mp4", std::process::id()));
        let (width, height, frames) = (640, 360, 30);
        init().unwrap();
        let caps = gst::Caps::builder("video/x-raw")
            .field("format", "BGRA")
            .field("width", width as i32)
            .field("height", height as i32)
            .field("framerate", gst::Fraction::new(60, 1))
            .build();
        let mut encoder = Encoder::build(&path, width, height, 60.0, Codec::H264, "x264enc", &caps).unwrap();
        for frame in 0..frames {
            assert!(encoder.append(
                frame as f64 / 60.0,
                Box::new(move |pixels, stride| {
                    for (y, row) in pixels.chunks_exact_mut(stride).enumerate() {
                        for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                            let v = detail(x, y, frame);
                            px.copy_from_slice(&[v, v, v, 255]);
                        }
                    }
                })
            ));
        }
        encoder.finish().unwrap();
        let (mut decoder, _) = super::super::movie::Decoder::open(path.to_str().unwrap(), height).unwrap();
        let mut count = 0;
        let mut squared_error = 0f64;
        while let Some((frame, picture)) = decoder.next().unwrap() {
            for (i, px) in picture.bgra.as_chunks::<4>().0.iter().enumerate() {
                let expected = detail(i % width as usize, i / width as usize, frame as usize);
                squared_error += (f64::from(px[0]) - f64::from(expected)).powi(2);
            }
            count += 1;
        }
        assert_eq!(count, frames);
        let mse = squared_error / (f64::from(width * height) * count as f64);
        let psnr = 10.0 * (255.0 * 255.0 / mse).log10();
        assert!(psnr > 30.0, "moving detail PSNR: {psnr:.2} dB");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn timestamp_gaps_survive_recording_and_random_access() {
        for codec in [Codec::H264, Codec::ProRes] {
            let path = std::env::temp_dir().join(format!(
                "dov-timestamps-{}.{}",
                std::process::id(),
                codec.extension()
            ));
            let mut encoder = Encoder::open(&path, 64, 48, 30.0, codec).unwrap();
            for (time, level) in [(0.0, 20u8), (1.0 / 30.0, 80), (0.4, 140), (0.9, 220)] {
                assert!(encoder.append(
                    time,
                    Box::new(move |pixels, _| {
                        for px in pixels.as_chunks_mut::<4>().0 {
                            px.copy_from_slice(&[level, level, level, 255]);
                        }
                    })
                ));
            }
            assert!(!encoder.append(0.8, Box::new(|_, _| panic!("out-of-order fill must not run"))));
            encoder.finish().unwrap();
            let (mut decoder, info) = super::super::movie::Decoder::open(path.to_str().unwrap(), 48).unwrap();
            let mut pictures = Vec::new();
            decoder.seek(0).unwrap();
            while let Some((n, frame)) = decoder.next().unwrap() {
                pictures.push((n, frame.bgra[0]));
            }
            assert!((info.duration() - (0.9 + 1.0 / 30.0)).abs() < 1.0 / info.fps);
            assert_eq!(pictures[0].0, 0);
            assert!(
                pictures.last().unwrap().0 > 3,
                "gaps must not collapse into contiguous picture indices"
            );
            assert!(pictures.windows(2).all(|w| w[0].0 < w[1].0));
            let movie = crate::Movie::open(path.to_str().unwrap(), 48);
            assert!(matches!(
                movie.wait_loaded(Duration::from_secs(5)),
                crate::MovieStatus::Ready(_)
            ));
            for (seconds, expected) in [(0.2, 80u8), (0.6, 140), (0.9, 220)] {
                let frame = (seconds * info.fps).round() as u32;
                movie.want(crate::Want {
                    frame,
                    first: 0,
                    last: info.frames - 1,
                    order: crate::Order::Around,
                });
                let picture = movie
                    .wait_for(frame, Duration::from_secs(5))
                    .expect("VFR gap picture");
                assert!(
                    picture.bgra[0].abs_diff(expected) < 8,
                    "at {seconds}s: {} expected {expected}",
                    picture.bgra[0]
                );
            }
            let _ = std::fs::remove_file(path);
        }
    }
}
