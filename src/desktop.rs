use std::io::{self, Read, Write};
use std::path::PathBuf;

use iced::futures::channel::mpsc::UnboundedSender;

use crate::library::{self, OpenRequest};

#[derive(Clone, Debug)]
pub enum Event {
    Open(Vec<OpenRequest>),
    #[cfg(windows)]
    Restore,
    #[cfg(windows)]
    TogglePlayback,
    #[cfg(windows)]
    Quit,
}

const REQUEST_LIMIT: usize = 1024 * 1024;

pub fn start(paths: Vec<PathBuf>, events: UnboundedSender<Event>) -> io::Result<bool> {
    platform::start(paths, events)
}

fn forward(mut stream: impl Read + Write, paths: &[PathBuf]) -> io::Result<()> {
    let data = serde_json::to_vec(paths)?;
    if data.len() > REQUEST_LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Too many files in the Open request.",
        ));
    }
    stream.write_all(&(data.len() as u32).to_le_bytes())?;
    stream.write_all(&data)?;
    let mut ack = [0];
    stream.read_exact(&mut ack)?;
    if ack != [1] {
        return Err(io::Error::other(
            "The running Ronova instance rejected the Open request.",
        ));
    }
    Ok(())
}

fn receive(mut stream: impl Read + Write, events: &UnboundedSender<Event>) -> io::Result<()> {
    let mut length = [0; 4];
    stream.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if length > REQUEST_LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Open request is too large.",
        ));
    }
    let mut data = vec![0; length];
    stream.read_exact(&mut data)?;
    let paths: Vec<PathBuf> = serde_json::from_slice(&data)?;
    deliver(paths, events);
    stream.write_all(&[1])
}

fn deliver(paths: Vec<PathBuf>, events: &UnboundedSender<Event>) {
    let files = paths
        .iter()
        .map(PathBuf::as_path)
        .filter_map(library::describe_path)
        .collect();
    let _ = events.unbounded_send(Event::Open(files));
}

pub fn startup_error(error: &io::Error) {
    eprintln!("Could not start Ronova: {error}");
    #[cfg(windows)]
    platform::message_box(&format!("Could not start Ronova: {error}"));
}

#[cfg(not(windows))]
mod platform {
    use super::*;
    use std::net::{TcpListener, TcpStream};
    use std::time::Duration;

    const ADDRESS: (&str, u16) = ("127.0.0.1", 45117);

    pub(super) fn start(paths: Vec<PathBuf>, events: UnboundedSender<Event>) -> io::Result<bool> {
        let listener = match TcpListener::bind(ADDRESS) {
            Ok(listener) => listener,
            Err(err) if err.kind() == io::ErrorKind::AddrInUse => {
                let stream = TcpStream::connect(ADDRESS)?;
                stream.set_read_timeout(Some(Duration::from_secs(2)))?;
                stream.set_write_timeout(Some(Duration::from_secs(2)))?;
                forward(stream, &paths)?;
                return Ok(false);
            }
            Err(err) => return Err(err),
        };
        if !paths.is_empty() {
            deliver(paths, &events);
        }
        std::thread::Builder::new()
            .name("ronova-open".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                    let _ = receive(stream, &events);
                }
            })?;
        Ok(true)
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::ffi::OsStr;
    use std::fs::{File, OpenOptions};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::ptr::null_mut;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{
        LocalFree, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenUser, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FlushFileBuffers, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX,
        SECURITY_IDENTIFICATION,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_REJECT_REMOTE_CLIENTS,
    };
    use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

    fn wide(value: &OsStr) -> Vec<u16> {
        value.encode_wide().chain(std::iter::once(0)).collect()
    }

    fn endpoint() -> io::Result<(String, String)> {
        let mut session = 0;
        let mut token = null_mut();
        unsafe {
            if ProcessIdToSessionId(std::process::id(), &mut session) == 0
                || OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let token = OwnedHandle::from_raw_handle(token);
            let mut size = 0;
            GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut size);
            if size == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut data = vec![0_usize; (size as usize).div_ceil(std::mem::size_of::<usize>())];
            if GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                data.as_mut_ptr().cast(),
                size,
                &mut size,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let user = &*data.as_ptr().cast::<TOKEN_USER>();
            let mut sid = null_mut();
            if ConvertSidToStringSidW(user.User.Sid, &mut sid) == 0 {
                return Err(io::Error::last_os_error());
            }
            let len = (0..).take_while(|&index| *sid.add(index) != 0).count();
            let user_sid = String::from_utf16_lossy(std::slice::from_raw_parts(sid, len));
            LocalFree(sid.cast());
            Ok((format!(r"\\.\pipe\Ronova.{user_sid}.{session}"), user_sid))
        }
    }

    fn listen(name: &str, user_sid: &str) -> io::Result<File> {
        let mut descriptor = null_mut();
        // Use the actual user SID: an elevated token can have a group as its default owner.
        let acl = format!("D:P(A;;GA;;;{user_sid})");
        let sddl = wide(OsStr::new(&acl));
        unsafe {
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let attributes = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            };
            let name = wide(OsStr::new(name));
            let handle = CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_REJECT_REMOTE_CLIENTS,
                1,
                4096,
                4096,
                0,
                &attributes,
            );
            let result = if handle == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
                Err(io::Error::last_os_error())
            } else {
                Ok(File::from_raw_handle(handle))
            };
            LocalFree(descriptor);
            result
        }
    }

    pub(super) fn start(paths: Vec<PathBuf>, events: UnboundedSender<Event>) -> io::Result<bool> {
        let (name, sid) = endpoint()?;
        let deadline = Instant::now() + Duration::from_secs(2);
        let pipe = loop {
            match listen(&name, &sid) {
                Ok(pipe) => break pipe,
                Err(err) if err.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => {
                    match OpenOptions::new()
                        .read(true)
                        .write(true)
                        .security_qos_flags(SECURITY_IDENTIFICATION)
                        .open(&name)
                    {
                        Ok(client) => {
                            forward(client, &paths)?;
                            return Ok(false);
                        }
                        Err(error)
                            if [ERROR_PIPE_BUSY as i32, ERROR_FILE_NOT_FOUND as i32]
                                .contains(&error.raw_os_error().unwrap_or_default())
                                && Instant::now() < deadline =>
                        {
                            std::thread::sleep(Duration::from_millis(30));
                        }
                        Err(error) => return Err(error),
                    }
                }
                Err(error) => return Err(error),
            }
        };
        if !paths.is_empty() {
            deliver(paths, &events);
        }
        std::thread::Builder::new()
            .name("ronova-open".into())
            .spawn(move || {
                let handle = pipe.as_raw_handle();
                loop {
                    unsafe {
                        if ConnectNamedPipe(handle, null_mut()) == 0
                            && io::Error::last_os_error().raw_os_error()
                                != Some(ERROR_PIPE_CONNECTED as i32)
                        {
                            break;
                        }
                        if receive(&pipe, &events).is_ok() {
                            FlushFileBuffers(handle);
                        }
                        DisconnectNamedPipe(handle);
                    }
                }
            })?;
        Ok(true)
    }

    #[cfg(test)]
    #[test]
    fn named_pipe_forwards_multiple_files() {
        let (name, sid) = endpoint().unwrap();
        let name = format!("{name}.test.{}", std::process::id());
        let temp = std::env::temp_dir().join(format!("ronova-pipe-{}", std::process::id()));
        std::fs::create_dir_all(&temp).unwrap();
        let paths = [temp.join("Test Δ file.wav"), temp.join("Test 🎞 clip.mp4")];
        for path in &paths {
            File::create(path).unwrap();
        }

        let pipe = listen(&name, &sid).unwrap();
        let (events, mut receiver) = iced::futures::channel::mpsc::unbounded();
        let server = std::thread::spawn(move || {
            unsafe {
                let handle = pipe.as_raw_handle();
                if ConnectNamedPipe(handle, null_mut()) == 0 {
                    assert_eq!(
                        io::Error::last_os_error().raw_os_error(),
                        Some(ERROR_PIPE_CONNECTED as i32)
                    );
                }
            }
            receive(&pipe, &events).unwrap();
            unsafe { FlushFileBuffers(pipe.as_raw_handle()) };
        });
        let client = OpenOptions::new()
            .read(true)
            .write(true)
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(&name)
            .unwrap();
        forward(client, &paths).unwrap();
        server.join().unwrap();
        let Event::Open(files) = receiver.try_recv().unwrap() else {
            panic!("Expected an Open event");
        };
        assert_eq!(files.len(), paths.len());
        for (file, path) in files.iter().zip(&paths) {
            assert_eq!(PathBuf::from(&file.path), *path);
            std::fs::remove_file(path).unwrap();
        }
        std::fs::remove_dir(temp).unwrap();
    }

    pub(super) fn message_box(message: &str) {
        let message = wide(OsStr::new(message));
        let title = wide(OsStr::new("Ronova"));
        unsafe {
            MessageBoxW(
                null_mut(),
                message.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            )
        };
    }
}

#[cfg(windows)]
pub fn tray(
    events: UnboundedSender<Event>,
) -> Result<tray_icon::TrayIcon, Box<dyn std::error::Error>> {
    use tray_icon::menu::{Menu, MenuEvent, MenuItem};
    use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let cover = image::load_from_memory(include_bytes!("../assets/icon.png"))?
        .resize_exact(32, 32, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    let icon = Icon::from_rgba(cover.into_raw(), 32, 32)?;
    let menu = Menu::new();
    let restore = MenuItem::new("Show Ronova", true, None);
    let toggle = MenuItem::new("Play / Pause", true, None);
    let quit = MenuItem::new("Quit", true, None);
    menu.append_items(&[&restore, &toggle, &quit])?;
    let tray = TrayIconBuilder::new()
        .with_icon(icon)
        .with_tooltip("Ronova")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()?;

    let (restore, toggle, quit) = (restore.id().clone(), toggle.id().clone(), quit.id().clone());
    let menu_events = events.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let action = if event.id == restore {
            Event::Restore
        } else if event.id == toggle {
            Event::TogglePlayback
        } else if event.id == quit {
            Event::Quit
        } else {
            return;
        };
        let _ = menu_events.unbounded_send(action);
    }));
    TrayIconEvent::set_event_handler(Some(move |event| {
        if matches!(
            event,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
        ) {
            let _ = events.unbounded_send(Event::Restore);
        }
    }));
    Ok(tray)
}
