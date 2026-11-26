use super::{Pipeline, error, init, map_sample};
use crate::movie::{Decode, Turn, upright};
use crate::{Frame, MovieInfo};
use gstreamer as gst;
use gstreamer_app as app;
use gstreamer_video::prelude::*;

/// Respect both host RAM and a container's memory limit when sizing the shared cache.
pub(crate) fn memory() -> Option<u64> {
    let mem = std::fs::read_to_string("/proc/meminfo").ok()?;
    let host = mem
        .lines()
        .find_map(|line| {
            line.strip_prefix("MemTotal:")?
                .split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()
        })?
        .checked_mul(1024)?;
    let mut limits = vec![host];
    // Walk the process's hierarchy: systemd and containers often put the
    // effective limit on a parent rather than the cgroup mount's root.
    if let Ok(groups) = std::fs::read_to_string("/proc/self/cgroup") {
        for line in groups.lines() {
            let mut fields = line.splitn(3, ':');
            let _ = fields.next();
            let controllers = fields.next().unwrap_or("");
            let relative = fields.next().unwrap_or("").trim_start_matches('/');
            let (root, file) = if controllers.is_empty() {
                (std::path::Path::new("/sys/fs/cgroup"), "memory.max")
            } else if controllers.split(',').any(|c| c == "memory") {
                (
                    std::path::Path::new("/sys/fs/cgroup/memory"),
                    "memory.limit_in_bytes",
                )
            } else {
                continue;
            };
            let path = root.join(relative);
            for parent in path.ancestors().take_while(|p| p.starts_with(root)) {
                if let Some(limit) = std::fs::read_to_string(parent.join(file))
                    .ok()
                    .and_then(|s| s.trim().parse::<u64>().ok())
                    .filter(|&n| n > 0)
                {
                    limits.push(limit);
                }
            }
        }
    }
    let limit = limits.into_iter().min().unwrap_or(host);
    Some(host.min(limit))
}

pub(crate) struct Decoder {
    pipeline: Pipeline,
    sink: app::AppSink,
    fps: f64,
    path: String,
    max_height: u32,
    software: bool,
    next_frame: u32,
    tail: Option<(u32, gst::Sample)>,
}

impl Decoder {
    pub(crate) fn open(path: &str, max_height: u32) -> Result<(Self, MovieInfo), String> {
        Self::open_inner(path, max_height, false).or_else(|e| {
            log::warn!("movie: automatic decoder failed ({e}); trying software");
            Self::open_inner(path, max_height, true)
        })
    }

    fn open_inner(path: &str, max_height: u32, software: bool) -> Result<(Self, MovieInfo), String> {
        init()?;
        let path = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
        let uri = gst::glib::filename_to_uri(&path, None).map_err(|e| e.to_string())?;
        let playbin = gst::ElementFactory::make("playbin")
            .property("uri", uri.as_str())
            .build()
            .map_err(|e| e.to_string())?;
        playbin.set_property_from_str(
            "flags",
            if software {
                "video+force-sw-decoders"
            } else {
                "video"
            },
        );
        let pipeline = Pipeline(
            playbin
                .downcast::<gst::Pipeline>()
                .map_err(|_| "playbin isn't a pipeline")?,
        );
        // videoflip consumes image-orientation tags; videoscale negotiates square pixels
        // and a bounded display height, preserving the source display aspect ratio.
        let bin = gst::Bin::new();
        let flip = gst::ElementFactory::make("videoflip")
            .property_from_str("video-direction", "auto")
            .build()
            .map_err(|e| e.to_string())?;
        let scale = gst::ElementFactory::make("videoscale")
            .build()
            .map_err(|e| e.to_string())?;
        let convert = gst::ElementFactory::make("videoconvert")
            .build()
            .map_err(|e| e.to_string())?;
        let caps = gst::Caps::builder("video/x-raw")
            .field("format", "BGRA")
            .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
            .field(
                "height",
                gst::IntRange::<i32>::new(1, max_height.max(1).min(i32::MAX as u32) as i32),
            )
            .build();
        let sink = app::AppSink::builder()
            .caps(&caps)
            .max_buffers(2)
            .drop(false)
            .sync(false)
            .enable_last_sample(false)
            .wait_on_eos(false)
            .build();
        bin.add_many([&flip, &scale, &convert, sink.upcast_ref()])
            .map_err(|e| e.to_string())?;
        gst::Element::link_many([&flip, &scale, &convert, sink.upcast_ref()]).map_err(|e| e.to_string())?;
        let pad = gst::GhostPad::with_target(&flip.static_pad("sink").ok_or("missing video sink pad")?)
            .map_err(|e| e.to_string())?;
        bin.add_pad(&pad).map_err(|e| e.to_string())?;
        pipeline.0.set_property("video-sink", &bin);
        pipeline
            .0
            .set_state(gst::State::Paused)
            .map_err(|e| e.to_string())?;
        let sample = sink
            .try_pull_preroll(gst::ClockTime::from_seconds(10))
            .ok_or_else(|| {
                error(&pipeline.0).unwrap_or_else(|| "no video preroll (missing decoder or timed out)".into())
            })?;
        let mapped = map_sample(&sample)?;
        let caps = sample.caps().ok_or("missing video caps")?;
        let info = gstreamer_video::VideoInfo::from_caps(caps).map_err(|e| e.to_string())?;
        let rate = info.fps();
        let mut fps = if rate.numer() > 0 {
            f64::from(rate.numer()) / f64::from(rate.denom())
        } else {
            30.0
        };
        // Some demuxers estimate caps from DTS (e.g. 59/2 for a 30 fps
        // H.264 clip with B frames). Prefer the picture's duration when it
        // corroborates that estimate, keeping the timeline aligned to PTS.
        if let Some(duration) = sample
            .buffer()
            .and_then(|b| b.duration())
            .filter(|d| !d.is_zero())
        {
            let measured = 1.0 / duration.seconds_f64();
            if (measured / fps - 1.0).abs() >= 0.02 {
                // VFR caps can contain an average as low as a few fps even
                // when adjacent pictures are 1/30 s apart. Keep a sufficiently
                // fine uniform timeline; picture selection still follows PTS.
                fps = fps.max(measured).max(30.0);
            } else if (measured - fps).abs() > 0.00001 {
                fps = measured;
            }
        }
        let duration = pipeline
            .0
            .query_duration::<gst::ClockTime>()
            .ok_or("video duration unavailable")?
            .seconds_f64();
        if duration <= 0.0 {
            return Err("the video is empty".into());
        }
        let movie = MovieInfo {
            width: mapped.width(),
            height: mapped.height(),
            fps,
            frames: (duration * fps).round().max(1.0) as u32,
        };
        Ok((
            Self {
                pipeline,
                sink,
                fps,
                path: path.to_string_lossy().into_owned(),
                max_height,
                software,
                next_frame: 0,
                tail: None,
            },
            movie,
        ))
    }

    fn read(&mut self) -> Result<Option<(u32, Frame)>, String> {
        if let Some(e) = error(&self.pipeline.0) {
            return Err(e);
        }
        self.pipeline
            .0
            .set_state(gst::State::Playing)
            .map_err(|e| e.to_string())?;
        let Some(sample) = self.sink.try_pull_sample(gst::ClockTime::from_seconds(5)) else {
            if let Some(e) = error(&self.pipeline.0) {
                return Err(e);
            }
            return if self.sink.is_eos() {
                if let Some((end, sample)) = self.tail.take().filter(|(end, _)| *end >= self.next_frame) {
                    self.next_frame = end.saturating_add(1);
                    Ok(Some((end, picture(&sample)?)))
                } else {
                    Ok(None)
                }
            } else {
                Err("video decoder timed out".into())
            };
        };
        let pts = sample
            .buffer()
            .and_then(|b| b.pts())
            .ok_or("video picture has no timestamp")?;
        // Stream time survives FLUSH seeks and timestamp offsets in containers.
        let time = sample
            .segment()
            .and_then(|s| s.downcast_ref::<gst::ClockTime>())
            .and_then(|s| s.to_stream_time(pts))
            .unwrap_or(pts);
        let n = (time.seconds_f64() * self.fps).round().max(0.0) as u32;

        let end = sample
            .buffer()
            .and_then(|b| b.duration())
            .map(|duration| ((time + duration).seconds_f64() * self.fps).round().max(1.0) as u32)
            .unwrap_or(n.saturating_add(1));
        let picture = picture(&sample)?;
        self.tail = Some((end.saturating_sub(1), sample));
        self.next_frame = n.saturating_add(1);
        Ok(Some((n, picture)))
    }
}

impl Decode for Decoder {
    fn seek(&mut self, frame: u32) -> Result<(), String> {
        // Starting at a preceding keyframe retains the picture spanning a VFR gap.
        self.pipeline
            .0
            .set_state(gst::State::Paused)
            .map_err(|e| e.to_string())?;
        self.pipeline
            .0
            .seek_simple(
                gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT | gst::SeekFlags::SNAP_BEFORE,
                gst::ClockTime::from_seconds_f64(f64::from(frame) / self.fps),
            )
            .map_err(|e| e.to_string())?;
        self.next_frame = frame;
        self.tail = None;
        Ok(())
    }

    fn next(&mut self) -> Result<Option<(u32, Frame)>, String> {
        match self.read() {
            Err(e) if !self.software => {
                log::warn!("movie: decoder failed ({e}); retrying in software");
                let (mut decoder, _) = Self::open_inner(&self.path, self.max_height, true)?;
                decoder.seek(self.next_frame)?;
                *self = decoder;
                self.read()
            }
            result => result,
        }
    }
}

fn picture(sample: &gst::Sample) -> Result<Frame, String> {
    let frame = map_sample(sample)?;
    let stride = usize::try_from(frame.plane_stride()[0]).map_err(|_| "negative video stride")?;
    upright(
        frame.plane_data(0).map_err(|e| e.to_string())?,
        frame.width() as usize,
        frame.height() as usize,
        stride,
        Turn::Upright,
    )
    .ok_or("invalid video buffer layout".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoder_seeks_without_using_the_cache() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/count.mov");
        let (mut decoder, info) = Decoder::open(path, 24).unwrap();
        assert_eq!((info.width, info.height, info.frames), (32, 24, 60));
        decoder.seek(0).unwrap();
        let mut reference = Vec::new();
        while let Some((n, frame)) = decoder.next().unwrap() {
            assert_eq!(n as usize, reference.len());
            reference.push(frame.bgra);
        }
        assert_eq!(reference.len(), 60);
        for target in [45, 3, 59, 0, 30, 10] {
            decoder.seek(target).unwrap();
            let picture = loop {
                let (n, picture) = decoder.next().unwrap().expect("target picture");
                if n >= target {
                    assert_eq!(n, target);
                    break picture;
                }
            };
            assert_eq!(picture.bgra, reference[target as usize], "seek to {target}");
        }
    }
}

#[cfg(test)]
mod orientation_tests {
    use super::*;

    #[test]
    fn anamorphic_portrait_movie_is_upright_and_square_pixel() {
        init().unwrap();
        let path = std::env::temp_dir().join(format!("dov-orientation-{}.mov", std::process::id()));
        let pipeline = Pipeline(gst::parse::launch("videotestsrc num-buffers=3 ! video/x-raw,width=80,height=40,framerate=30/1,pixel-aspect-ratio=2/1 ! x264enc tune=zerolatency ! h264parse ! taginject tags=\"image-orientation=rotate-90\" ! qtmux ! filesink name=file").unwrap().downcast::<gst::Pipeline>().unwrap());
        pipeline
            .0
            .by_name("file")
            .unwrap()
            .set_property("location", path.to_str().unwrap());
        pipeline.0.set_state(gst::State::Playing).unwrap();
        let message = pipeline
            .0
            .bus()
            .unwrap()
            .timed_pop_filtered(
                gst::ClockTime::from_seconds(5),
                &[gst::MessageType::Eos, gst::MessageType::Error],
            )
            .expect("fixture completes");
        assert!(
            matches!(message.view(), gst::MessageView::Eos(_)),
            "{:?}",
            message.view()
        );
        drop(pipeline);
        let (mut decoder, info) = Decoder::open(path.to_str().unwrap(), 80).unwrap();
        assert_eq!((info.width, info.height), (20, 80));
        decoder.seek(0).unwrap();
        let (_, picture) = decoder.next().unwrap().unwrap();
        assert_eq!((picture.width, picture.height), (20, 80));
        let _ = std::fs::remove_file(path);
    }
}
