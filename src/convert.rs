use std::ffi::OsStr;
use std::fmt;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, Sender},
    Arc,
};
use std::thread;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Preset {
    #[default]
    Mp3,
    Aac,
    Flac,
    Wav,
    Mp4,
    Webm,
    RemuxMp4,
}

impl Preset {
    pub const ALL: [Self; 7] = [
        Self::Mp3,
        Self::Aac,
        Self::Flac,
        Self::Wav,
        Self::Mp4,
        Self::Webm,
        Self::RemuxMp4,
    ];

    fn extension(self) -> &'static str {
        match self {
            Self::Mp3 => "mp3",
            Self::Aac => "m4a",
            Self::Flac => "flac",
            Self::Wav => "wav",
            Self::Mp4 | Self::RemuxMp4 => "mp4",
            Self::Webm => "webm",
        }
    }

    fn encoder_args(self) -> &'static [&'static str] {
        match self {
            Self::Mp3 => &["-map", "0:a:0", "-c:a", "libmp3lame", "-q:a", "2"],
            Self::Aac => &["-map", "0:a:0", "-c:a", "aac", "-b:a", "192k"],
            Self::Flac => &["-map", "0:a:0", "-c:a", "flac"],
            Self::Wav => &["-map", "0:a:0", "-c:a", "pcm_s16le"],
            Self::Mp4 => &[
                "-map",
                "0:V:0",
                "-map",
                "0:a:0?",
                "-c:v",
                "libx264",
                "-crf",
                "20",
                "-preset",
                "fast",
                "-vf",
                "scale=ceil(iw/2)*2:ceil(ih/2)*2",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-b:a",
                "192k",
                "-movflags",
                "+faststart",
            ],
            Self::Webm => &[
                "-map",
                "0:V:0",
                "-map",
                "0:a:0?",
                "-c:v",
                "libvpx-vp9",
                "-crf",
                "30",
                "-b:v",
                "0",
                "-c:a",
                "libopus",
            ],
            Self::RemuxMp4 => &[
                "-map",
                "0:V:0",
                "-map",
                "0:a:0?",
                "-c",
                "copy",
                "-movflags",
                "+faststart",
            ],
        }
    }
}

impl fmt::Display for Preset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Mp3 => "MP3 audio",
            Self::Aac => "AAC audio (.m4a)",
            Self::Flac => "FLAC audio",
            Self::Wav => "WAV audio",
            Self::Mp4 => "MP4 video (H.264)",
            Self::Webm => "WebM video (VP9)",
            Self::RemuxMp4 => "MP4 remux (copy streams)",
        })
    }
}

#[derive(Debug)]
pub enum Event {
    Started(usize),
    Progress(usize, f32),
    Finished(usize, Result<PathBuf, String>),
    Done,
}

pub struct Batch {
    pub events: Receiver<Event>,
    cancel: Arc<AtomicBool>,
}

impl Batch {
    pub fn start(paths: Vec<PathBuf>, folder: Option<PathBuf>, preset: Preset) -> io::Result<Self> {
        let (send, events) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        thread::Builder::new()
            .name("ronova-convert".into())
            .spawn(move || {
                for (index, input) in paths.into_iter().enumerate() {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let _ = send.send(Event::Started(index));
                    let result = convert(&input, folder.as_deref(), preset, index, &send, &stop);
                    if stop.load(Ordering::Relaxed) && result.is_err() {
                        break;
                    }
                    let _ = send.send(Event::Finished(index, result.map_err(|e| e.to_string())));
                }
                let _ = send.send(Event::Done);
            })?;
        Ok(Self { events, cancel })
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Drop for Batch {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn tool(name: &str) -> Command {
    let executable = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    };
    let adjacent = std::env::current_exe()
        .ok()
        .map(|exe| exe.with_file_name(&executable));
    let path = adjacent
        .filter(|path| path.is_file())
        .unwrap_or_else(|| executable.into());
    let mut command = Command::new(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command.stdin(Stdio::null());
    command
}

fn wait(child: &mut Child, stop: &AtomicBool) -> io::Result<ExitStatus> {
    loop {
        if stop.load(Ordering::Relaxed) {
            let _ = child.kill();
            child.wait()?;
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Conversion cancelled",
            ));
        }
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        thread::sleep(Duration::from_millis(40));
    }
}

fn duration(path: &Path, stop: &AtomicBool) -> Option<f64> {
    let mut child = tool("ffprobe")
        .args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file,pipe",
            "-show_entries",
            "format=duration",
            "-of",
            "default=nw=1:nk=1",
            "-i",
        ])
        .arg(path)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if !wait(&mut child, stop).ok()?.success() {
        return None;
    }
    let mut value = String::new();
    child.stdout.take()?.read_to_string(&mut value).ok()?;
    value
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|s| s.is_finite() && *s > 0.0)
}

fn convert(
    input: &Path,
    folder: Option<&Path>,
    preset: Preset,
    index: usize,
    events: &Sender<Event>,
    stop: &AtomicBool,
) -> io::Result<PathBuf> {
    let input = std::path::absolute(input)?;
    if !input.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Choose a media file.",
        ));
    }
    let folder = folder
        .or_else(|| input.parent())
        .ok_or_else(|| io::Error::other("No output folder"))?;
    let folder = std::path::absolute(folder)?;
    let extension = preset.extension();
    let temp = tempfile::Builder::new()
        .prefix(".ronova-")
        .suffix(&format!(".{extension}"))
        .tempfile_in(&folder)?
        .into_temp_path();
    let duration = duration(&input, stop);
    if stop.load(Ordering::Relaxed) {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Conversion cancelled",
        ));
    }

    let mut child = tool("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-nostats",
            "-y",
            "-protocol_whitelist",
            "file,pipe",
            "-progress",
            "pipe:1",
            "-i",
        ])
        .arg(&input)
        .args(preset.encoder_args())
        .args(["-map_metadata", "0"])
        .arg(&*temp)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| {
            if err.kind() == io::ErrorKind::NotFound {
                io::Error::new(
                    err.kind(),
                    "FFmpeg was not found. Install it or put ffmpeg beside Ronova.",
                )
            } else {
                err
            }
        })?;
    let progress = BufReader::new(child.stdout.take().expect("piped FFmpeg stdout"));
    let errors = BufReader::new(child.stderr.take().expect("piped FFmpeg stderr"));
    let status = thread::scope(|scope| {
        let report = scope.spawn(move || {
            let mut last = -1.0;
            for line in progress.lines().map_while(Result::ok) {
                let Some(value) = line.strip_prefix("out_time_us=") else {
                    continue;
                };
                if let (Some(seconds), Ok(micros)) = (duration, value.parse::<f64>()) {
                    let fraction = (micros / 1_000_000.0 / seconds).clamp(0.0, 0.99) as f32;
                    if fraction >= last + 0.01 {
                        let _ = events.send(Event::Progress(index, fraction));
                        last = fraction;
                    }
                }
            }
        });
        let stderr = scope.spawn(move || {
            let mut tail = std::collections::VecDeque::new();
            for line in errors.lines().map_while(Result::ok) {
                if tail.len() == 6 {
                    tail.pop_front();
                }
                tail.push_back(line);
            }
            tail.into_iter().collect::<Vec<_>>().join("\n")
        });
        let status = wait(&mut child, stop);
        let _ = report.join();
        let stderr = stderr.join().unwrap_or_default();
        let status = status?;
        if status.success() {
            Ok(())
        } else if stderr.is_empty() {
            Err(io::Error::other(format!("FFmpeg exited with {status}")))
        } else {
            Err(io::Error::other(stderr))
        }
    });
    status?;
    if stop.load(Ordering::Relaxed) {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Conversion cancelled",
        ));
    }

    let stem = input.file_stem().unwrap_or_else(|| OsStr::new("media"));
    persist(temp, &folder, stem, extension)
}

fn persist(
    mut temp: tempfile::TempPath,
    folder: &Path,
    stem: &OsStr,
    extension: &str,
) -> io::Result<PathBuf> {
    for index in 1..=10_000 {
        let mut filename = stem.to_os_string();
        filename.push(if index == 1 {
            format!("-converted.{extension}")
        } else {
            format!("-converted-{index}.{extension}")
        });
        let path = folder.join(filename);
        match temp.persist_noclobber(&path) {
            Ok(()) => return Ok(path),
            Err(err) if err.error.kind() == io::ErrorKind::AlreadyExists => temp = err.path,
            Err(err) => return Err(err.error),
        }
    }
    Err(io::Error::other("Too many files with the same output name"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_names_keep_existing_files() {
        let folder = tempfile::tempdir().unwrap();
        let existing = folder.path().join("test-converted.mp3");
        std::fs::write(&existing, "keep").unwrap();
        let temp = tempfile::NamedTempFile::new_in(folder.path()).unwrap();
        std::fs::write(temp.path(), "output").unwrap();

        let path = persist(
            temp.into_temp_path(),
            folder.path(),
            OsStr::new("test"),
            "mp3",
        )
        .unwrap();

        assert_eq!(path, folder.path().join("test-converted-2.mp3"));
        assert_eq!(std::fs::read_to_string(existing).unwrap(), "keep");
        assert_eq!(std::fs::read_to_string(path).unwrap(), "output");
    }

    #[test]
    #[ignore = "requires ffmpeg, ffprobe, and H.264/AAC encoders"]
    fn converts_audio_video_and_remuxes() {
        let directory = tempfile::tempdir().unwrap();
        let input = directory.path().join("Ronova Δ sample.mkv");
        let status = tool("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=96x64:rate=10",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=44100:cl=mono",
                "-t",
                "1",
                "-c:v",
                "libx264",
                "-c:a",
                "aac",
            ])
            .arg(&input)
            .status()
            .unwrap();
        assert!(status.success());
        let (events, _rx) = mpsc::channel();
        let stop = AtomicBool::new(false);
        for preset in [Preset::Flac, Preset::Mp4, Preset::RemuxMp4] {
            let output = convert(&input, None, preset, 0, &events, &stop).unwrap();
            assert!(
                duration(&output, &stop).unwrap() > 0.5,
                "{}",
                output.display()
            );
        }
        assert!(input.is_file());
    }
}

#[derive(Debug)]
pub enum Status {
    Queued,
    Working(Option<f32>),
    Complete(PathBuf),
    Failed(String),
    Cancelled,
}

pub struct Job {
    pub input: PathBuf,
    pub status: Status,
}

#[derive(Default)]
pub struct Converter {
    pub jobs: Vec<Job>,
    pub preset: Preset,
    pub output: String,
    pub input: String,
    pub batch: Option<Batch>,
    pub cancelling: bool,
}

impl Converter {
    pub fn add(&mut self, paths: Vec<PathBuf>) -> usize {
        if self.batch.is_some() {
            return 0;
        }
        let before = self.jobs.len();
        for path in paths {
            if let Ok(path) = std::path::absolute(path) {
                if path.is_file() && !self.jobs.iter().any(|job| job.input == path) {
                    self.jobs.push(Job {
                        input: path,
                        status: Status::Queued,
                    });
                }
            }
        }
        self.jobs.len() - before
    }

    pub fn start(&mut self) -> io::Result<()> {
        if self.batch.is_some() || self.jobs.is_empty() {
            return Ok(());
        }
        let folder = (!self.output.trim().is_empty()).then(|| PathBuf::from(self.output.trim()));
        if folder.as_ref().is_some_and(|path| !path.is_dir()) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Choose an existing output folder.",
            ));
        }
        let paths = self.jobs.iter().map(|job| job.input.clone()).collect();
        self.batch = Some(Batch::start(paths, folder, self.preset)?);
        self.cancelling = false;
        for job in &mut self.jobs {
            job.status = Status::Queued;
        }
        Ok(())
    }

    pub fn cancel(&mut self) {
        if let Some(batch) = &self.batch {
            batch.cancel();
            self.cancelling = true;
        }
    }

    pub fn poll(&mut self) {
        if let Some(batch) = &self.batch {
            loop {
                match batch.events.try_recv() {
                    Ok(Event::Started(i)) => self.jobs[i].status = Status::Working(None),
                    Ok(Event::Progress(i, part)) => {
                        self.jobs[i].status = Status::Working(Some(part))
                    }
                    Ok(Event::Finished(i, result)) => {
                        self.jobs[i].status = match result {
                            Ok(path) => Status::Complete(path),
                            Err(err) => Status::Failed(err),
                        };
                    }
                    Ok(Event::Done) | Err(mpsc::TryRecvError::Disconnected) => {
                        self.batch = None;
                        for job in &mut self.jobs {
                            if matches!(job.status, Status::Queued | Status::Working(_)) {
                                job.status = if self.cancelling {
                                    Status::Cancelled
                                } else {
                                    Status::Failed(
                                        "Conversion stopped before completing this file.".into(),
                                    )
                                };
                            }
                        }
                        self.cancelling = false;
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                }
            }
        }
    }
}
