//! The pseudoconsole that Kodosi brings along.

use std::{
    io::{self, PipeReader, PipeWriter},
    os::windows::io::AsRawHandle as _,
    path::{Path, PathBuf},
    ptr,
    sync::OnceLock,
};

use windows_sys::Win32::{
    Foundation::HANDLE,
    System::{
        Console::{COORD, HPCON},
        LibraryLoader::{
            GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
            LoadLibraryExW,
        },
    },
};

use super::wide;
use crate::{KodosiError, Result};

const PSEUDOCONSOLE_GLYPH_WIDTH_GRAPHEMES: u32 = 0x08;

type CreateFn = unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> i32;
type ResizeFn = unsafe extern "system" fn(HPCON, COORD) -> i32;
type ReleaseFn = unsafe extern "system" fn(HPCON) -> i32;
type CloseFn = unsafe extern "system" fn(HPCON);

#[derive(Debug)]
struct Conpty {
    create: CreateFn,
    resize: ResizeFn,
    release: ReleaseFn,
    close: CloseFn,
}

fn conpty() -> Result<&'static Conpty> {
    static API: OnceLock<std::result::Result<Conpty, String>> = OnceLock::new();
    API.get_or_init(load_conpty)
        .as_ref()
        .map_err(|message| KodosiError::Spawn(message.clone()))
}

fn conpty_directory() -> Option<PathBuf> {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|executable| executable.parent().map(Path::to_path_buf))
        .filter(|directory| directory.join("conpty.dll").is_file());
    beside.or_else(|| {
        std::env::var_os("KODOSI_CONPTY_DIR")
            .map(PathBuf::from)
            .filter(|directory| directory.is_absolute() && directory.join("conpty.dll").is_file())
    })
}

fn load_conpty() -> std::result::Result<Conpty, String> {
    let path = conpty_directory()
        .ok_or("conpty.dll is missing; reinstall Kodosi")?
        .join("conpty.dll");
    let module = unsafe {
        LoadLibraryExW(
            wide(path.as_os_str()).as_ptr(),
            ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if module.is_null() {
        return Err(format!(
            "could not load {}: {}",
            path.display(),
            io::Error::last_os_error()
        ));
    }
    let symbol = |name: &'static [u8]| {
        unsafe { GetProcAddress(module, name.as_ptr()) }.ok_or_else(|| {
            format!(
                "conpty.dll has no {}",
                String::from_utf8_lossy(&name[..name.len() - 1])
            )
        })
    };
    unsafe {
        Ok(Conpty {
            create: std::mem::transmute::<unsafe extern "system" fn() -> isize, CreateFn>(symbol(
                b"ConptyCreatePseudoConsole\0",
            )?),
            resize: std::mem::transmute::<unsafe extern "system" fn() -> isize, ResizeFn>(symbol(
                b"ConptyResizePseudoConsole\0",
            )?),
            release: std::mem::transmute::<unsafe extern "system" fn() -> isize, ReleaseFn>(
                symbol(b"ConptyReleasePseudoConsole\0")?,
            ),
            close: std::mem::transmute::<unsafe extern "system" fn() -> isize, CloseFn>(symbol(
                b"ConptyClosePseudoConsole\0",
            )?),
        })
    }
}

fn hresult(code: i32) -> io::Result<()> {
    if code >= 0 {
        return Ok(());
    }
    let code = code.cast_unsigned();
    Err(if code & 0xFFFF_0000 == 0x8007_0000 {
        io::Error::from_raw_os_error((code & 0xFFFF).cast_signed())
    } else {
        io::Error::other(format!("ConPTY failed with 0x{code:08X}"))
    })
}

fn size(rows: u16, cols: u16) -> COORD {
    COORD {
        X: i16::try_from(cols.max(1)).unwrap_or(i16::MAX),
        Y: i16::try_from(rows.max(1)).unwrap_or(i16::MAX),
    }
}

#[derive(Debug)]
pub(super) struct Console {
    api: &'static Conpty,
    handle: HPCON,
}

impl Console {
    pub(super) fn open(
        rows: u16,
        cols: u16,
        input: &PipeReader,
        output: &PipeWriter,
    ) -> Result<Self> {
        let api = conpty()?;
        let mut handle: HPCON = 0;
        hresult(unsafe {
            (api.create)(
                size(rows, cols),
                input.as_raw_handle(),
                output.as_raw_handle(),
                PSEUDOCONSOLE_GLYPH_WIDTH_GRAPHEMES,
                &raw mut handle,
            )
        })?;
        Ok(Self { api, handle })
    }

    pub(super) const fn handle(&self) -> HPCON {
        self.handle
    }

    pub(super) fn resize(&self, rows: u16, cols: u16) -> io::Result<()> {
        hresult(unsafe { (self.api.resize)(self.handle, size(rows, cols)) })
    }

    /// From here on the console ends with the last program in it.
    pub(super) fn release(&self) {
        drop(hresult(unsafe { (self.api.release)(self.handle) }));
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        unsafe { (self.api.close)(self.handle) };
    }
}
