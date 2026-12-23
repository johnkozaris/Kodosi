mod types;

use std::{
    ffi::{c_int, c_uint, c_void},
    fs::File,
    os::fd::AsRawFd,
    path::Path,
    ptr,
    sync::{Arc, OnceLock},
};

pub(super) use types::*;

use crate::Dmabuf;

macro_rules! library {
    ($($name:ident = $symbol:literal: fn($($argument:ty),*) -> $result:ty;)*) => {
        struct Library {
            $($name: unsafe extern "C" fn($($argument),*) -> $result,)*
        }

        impl Library {
            fn open() -> Option<Self> {
                // SAFETY: the name is a C string.
                let library = unsafe {
                    libc::dlopen(c"libva-drm.so.2".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL)
                };
                if library.is_null() {
                    return None;
                }
                Some(Self {
                    $($name: {
                        // SAFETY: the library is open and the name is a C string.
                        let function = unsafe { libc::dlsym(library, $symbol.as_ptr()) };
                        if function.is_null() {
                            return None;
                        }
                        // SAFETY: libva declares the function with this signature.
                        unsafe {
                            std::mem::transmute::<
                                *mut c_void,
                                unsafe extern "C" fn($($argument),*) -> $result,
                            >(function)
                        }
                    },)*
                })
            }
        }
    };
}

library! {
    display_drm = c"vaGetDisplayDRM": fn(c_int) -> Handle;
    initialize = c"vaInitialize": fn(Handle, *mut c_int, *mut c_int) -> Status;
    terminate = c"vaTerminate": fn(Handle) -> Status;
    error_messages = c"vaSetErrorCallback": fn(Handle, Option<Message>, *mut c_void) -> Option<Message>;
    info_messages = c"vaSetInfoCallback": fn(Handle, Option<Message>, *mut c_void) -> Option<Message>;
    most_entrypoints = c"vaMaxNumEntrypoints": fn(Handle) -> c_int;
    entrypoints = c"vaQueryConfigEntrypoints": fn(Handle, c_int, *mut c_int, *mut c_int) -> Status;
    attributes = c"vaGetConfigAttributes": fn(Handle, c_int, c_int, *mut ConfigAttribute, c_int) -> Status;
    create_config = c"vaCreateConfig": fn(Handle, c_int, c_int, *mut ConfigAttribute, c_int, *mut Id) -> Status;
    destroy_config = c"vaDestroyConfig": fn(Handle, Id) -> Status;
    create_surfaces = c"vaCreateSurfaces": fn(Handle, c_uint, c_uint, c_uint, *mut Id, c_uint, *mut SurfaceAttribute, c_uint) -> Status;
    destroy_surfaces = c"vaDestroySurfaces": fn(Handle, *mut Id, c_int) -> Status;
    create_context = c"vaCreateContext": fn(Handle, Id, c_int, c_int, c_int, *mut Id, c_int, *mut Id) -> Status;
    destroy_context = c"vaDestroyContext": fn(Handle, Id) -> Status;
    create_buffer = c"vaCreateBuffer": fn(Handle, Id, c_int, c_uint, c_uint, *mut c_void, *mut Id) -> Status;
    destroy_buffer = c"vaDestroyBuffer": fn(Handle, Id) -> Status;
    map_buffer = c"vaMapBuffer": fn(Handle, Id, *mut *mut c_void) -> Status;
    unmap_buffer = c"vaUnmapBuffer": fn(Handle, Id) -> Status;
    derive_image = c"vaDeriveImage": fn(Handle, Id, *mut Image) -> Status;
    destroy_image = c"vaDestroyImage": fn(Handle, Id) -> Status;
    begin_picture = c"vaBeginPicture": fn(Handle, Id, Id) -> Status;
    render_picture = c"vaRenderPicture": fn(Handle, Id, *mut Id, c_int) -> Status;
    end_picture = c"vaEndPicture": fn(Handle, Id) -> Status;
    sync_surface = c"vaSyncSurface": fn(Handle, Id) -> Status;
    surface_attributes = c"vaQuerySurfaceAttributes": fn(Handle, Id, *mut SurfaceAttribute, *mut c_uint) -> Status;
}

fn library() -> Option<&'static Library> {
    static LIBRARY: OnceLock<Option<Library>> = OnceLock::new();
    LIBRARY.get_or_init(Library::open).as_ref()
}

fn checked(status: Status) -> Result<(), Status> {
    (status == SUCCESS).ok_or(status)
}

fn int(value: usize) -> Result<c_int, Status> {
    c_int::try_from(value).map_err(|_| OUT_OF_RANGE)
}

fn unsigned(value: usize) -> Result<c_uint, Status> {
    c_uint::try_from(value).map_err(|_| OUT_OF_RANGE)
}

/// The linked segments and all non-null data pointers must stay valid for this call.
unsafe fn coded_bytes(mut segment: *const CodedSegment) -> Result<Vec<u8>, Status> {
    let mut data = Vec::new();
    // SAFETY: the caller keeps the entire segment list mapped.
    while let Some(current) = unsafe { segment.as_ref() } {
        if current.status & BAD_BITSTREAM != 0 {
            return Err(ENCODING_ERROR);
        }
        if current.size > 0 {
            if current.data.is_null() {
                return Err(ENCODING_ERROR);
            }
            // SAFETY: this mapped segment contains size bytes.
            data.extend_from_slice(unsafe {
                std::slice::from_raw_parts(current.data, current.size as usize)
            });
        }
        segment = current.next;
    }
    if data.is_empty() {
        return Err(ENCODING_ERROR);
    }
    Ok(data)
}

pub(crate) struct Display {
    library: &'static Library,
    handle: Handle,
    _node: File,
}

// SAFETY: libva is thread-safe per display, and one thread at a time uses a context or surface.
unsafe impl Send for Display {}
// SAFETY: libva is thread-safe per display, and one thread at a time uses a context or surface.
unsafe impl Sync for Display {}

impl Display {
    pub(super) fn open(node: &Path) -> Option<Self> {
        let library = library()?;
        let node = File::options().read(true).write(true).open(node).ok()?;
        // SAFETY: the descriptor stays open as long as the display.
        let handle = unsafe { (library.display_drm)(node.as_raw_fd()) };
        if handle.is_null() {
            return None;
        }
        let display = Self {
            library,
            handle,
            _node: node,
        };
        let (mut major, mut minor) = (0, 0);
        // SAFETY: the display is valid; without callbacks libva prints nothing.
        let status = unsafe {
            (library.error_messages)(handle, None, ptr::null_mut());
            (library.info_messages)(handle, None, ptr::null_mut());
            (library.initialize)(handle, &raw mut major, &raw mut minor)
        };
        (status == SUCCESS).then_some(display)
    }

    pub(super) fn entrypoints(&self, profile: c_int) -> Vec<c_int> {
        // SAFETY: the display is initialized.
        let most = unsafe { (self.library.most_entrypoints)(self.handle) };
        let mut entrypoints = vec![0; usize::try_from(most).unwrap_or_default()];
        let mut count = 0;
        // SAFETY: the list holds as many entrypoints as libva reports at most.
        let status = unsafe {
            (self.library.entrypoints)(
                self.handle,
                profile,
                entrypoints.as_mut_ptr(),
                &raw mut count,
            )
        };
        let found = if status == SUCCESS {
            usize::try_from(count).unwrap_or_default()
        } else {
            0
        };
        entrypoints.truncate(found);
        entrypoints
    }

    pub(super) fn attributes<const N: usize>(
        &self,
        profile: c_int,
        entrypoint: c_int,
        kinds: [c_int; N],
    ) -> Option<[u32; N]> {
        let mut attributes = kinds.map(|kind| ConfigAttribute { kind, value: 0 });
        // SAFETY: the list holds `N` attributes.
        let status = unsafe {
            (self.library.attributes)(
                self.handle,
                profile,
                entrypoint,
                attributes.as_mut_ptr(),
                int(N).ok()?,
            )
        };
        (status == SUCCESS).then(|| attributes.map(|attribute| attribute.value))
    }

    pub(super) fn create_config(
        &self,
        profile: c_int,
        entrypoint: c_int,
        attributes: &[ConfigAttribute],
    ) -> Result<Id, Status> {
        let mut attributes = attributes.to_vec();
        let mut config = NO_ID;
        // SAFETY: the list and the out pointer are valid for the call.
        checked(unsafe {
            (self.library.create_config)(
                self.handle,
                profile,
                entrypoint,
                attributes.as_mut_ptr(),
                int(attributes.len())?,
                &raw mut config,
            )
        })?;
        Ok(config)
    }

    pub(super) fn alignment(&self, config: Id) -> (usize, usize) {
        let mut count: c_uint = 0;
        // SAFETY: without a list, libva only counts the attributes.
        let counted = unsafe {
            (self.library.surface_attributes)(self.handle, config, ptr::null_mut(), &raw mut count)
        };
        let mut attributes: Vec<SurfaceAttribute> = (0..count)
            .map(|_| SurfaceAttribute {
                kind: 0,
                flags: 0,
                value_kind: 0,
                value: Value { integer: 0 },
            })
            .collect();
        // SAFETY: the list holds `count` attributes.
        let listed = counted == SUCCESS
            && unsafe {
                (self.library.surface_attributes)(
                    self.handle,
                    config,
                    attributes.as_mut_ptr(),
                    &raw mut count,
                )
            } == SUCCESS;
        attributes
            .iter()
            .take(if listed { count as usize } else { 0 })
            .find(|attribute| attribute.kind == ATTRIBUTE_ALIGNMENT)
            .map_or((1, 1), |attribute| {
                // SAFETY: libva sets the alignment as an integer.
                let log2 = unsafe { attribute.value.integer }.cast_unsigned();
                (1 << (log2 & 0xf), 1 << ((log2 >> 4) & 0xf))
            })
    }

    pub(super) fn destroy_config(&self, config: Id) {
        // SAFETY: the config belongs to this display.
        unsafe { (self.library.destroy_config)(self.handle, config) };
    }

    pub(super) fn create_surfaces<const N: usize>(
        &self,
        format: u32,
        fourcc: u32,
        (width, height): (usize, usize),
    ) -> Result<[Id; N], Status> {
        let mut surfaces = [NO_ID; N];
        let mut attribute = SurfaceAttribute {
            kind: ATTRIBUTE_PIXEL_FORMAT,
            flags: SETTABLE,
            value_kind: INTEGER,
            value: Value {
                integer: fourcc.cast_signed(),
            },
        };
        // SAFETY: the list holds `N` surfaces, and the attribute lives for the call.
        checked(unsafe {
            (self.library.create_surfaces)(
                self.handle,
                format,
                unsigned(width)?,
                unsigned(height)?,
                surfaces.as_mut_ptr(),
                unsigned(N)?,
                &raw mut attribute,
                1,
            )
        })?;
        Ok(surfaces)
    }

    fn import(&self, buffer: &Dmabuf<'_>) -> Result<Id, Status> {
        let (fourcc, drm_format) = if buffer.red_first {
            (FOURCC_RGBX, DRM_XBGR8888)
        } else {
            (FOURCC_BGRX, DRM_XRGB8888)
        };
        let size = buffer
            .pitch
            .checked_mul(buffer.height)
            .and_then(|plane| plane.checked_add(buffer.offset))
            .ok_or(OUT_OF_RANGE)?;
        let mut descriptor = PrimeDescriptor {
            fourcc,
            width: buffer.width,
            height: buffer.height,
            object_count: 1,
            layer_count: 1,
            ..PrimeDescriptor::default()
        };
        descriptor.objects[0] = PrimeObject {
            fd: buffer.fd.as_raw_fd(),
            size,
            modifier: buffer.modifier,
        };
        descriptor.layers[0] = PrimeLayer {
            drm_format,
            plane_count: 1,
            offsets: [buffer.offset, 0, 0, 0],
            pitches: [buffer.pitch, 0, 0, 0],
            ..PrimeLayer::default()
        };
        let mut attributes = [
            SurfaceAttribute {
                kind: ATTRIBUTE_MEMORY_TYPE,
                flags: SETTABLE,
                value_kind: INTEGER,
                value: Value {
                    integer: DRM_PRIME_2,
                },
            },
            SurfaceAttribute {
                kind: ATTRIBUTE_EXTERNAL_BUFFERS,
                flags: SETTABLE,
                value_kind: POINTER,
                value: Value {
                    pointer: (&raw mut descriptor).cast(),
                },
            },
        ];
        let mut surface = NO_ID;
        // SAFETY: the attributes outlive the call, and the driver leaves the descriptor open.
        checked(unsafe {
            (self.library.create_surfaces)(
                self.handle,
                FORMAT_RGB32,
                buffer.width,
                buffer.height,
                &raw mut surface,
                1,
                attributes.as_mut_ptr(),
                unsigned(attributes.len())?,
            )
        })?;
        Ok(surface)
    }

    pub(super) fn destroy_surfaces(&self, surfaces: &mut [Id]) {
        if let Ok(count) = int(surfaces.len()) {
            // SAFETY: the surfaces belong to this display.
            unsafe { (self.library.destroy_surfaces)(self.handle, surfaces.as_mut_ptr(), count) };
        }
    }

    pub(super) fn create_context(
        &self,
        config: Id,
        (width, height): (usize, usize),
        targets: &[Id],
    ) -> Result<Id, Status> {
        let mut targets = targets.to_vec();
        let mut context = NO_ID;
        // SAFETY: the list and the out pointer are valid for the call.
        checked(unsafe {
            (self.library.create_context)(
                self.handle,
                config,
                int(width)?,
                int(height)?,
                PROGRESSIVE,
                targets.as_mut_ptr(),
                int(targets.len())?,
                &raw mut context,
            )
        })?;
        Ok(context)
    }

    pub(super) fn destroy_context(&self, context: Id) {
        // SAFETY: the context belongs to this display.
        unsafe { (self.library.destroy_context)(self.handle, context) };
    }

    pub(super) fn create_coded(&self, context: Id, size: usize) -> Result<Id, Status> {
        let mut buffer = NO_ID;
        // SAFETY: without data, libva allocates `size` bytes.
        checked(unsafe {
            (self.library.create_buffer)(
                self.handle,
                context,
                CODED,
                unsigned(size)?,
                1,
                ptr::null_mut(),
                &raw mut buffer,
            )
        })?;
        Ok(buffer)
    }

    pub(super) fn create_buffer(
        &self,
        context: Id,
        kind: c_int,
        bytes: &[u8],
    ) -> Result<Id, Status> {
        // SAFETY: libva copies the bytes, which live for the call.
        unsafe { self.copied(context, kind, bytes.as_ptr().cast(), bytes.len()) }
    }

    pub(super) fn create_parameters<T>(
        &self,
        context: Id,
        kind: c_int,
        parameters: &T,
    ) -> Result<Id, Status> {
        // SAFETY: the parameters live for the call, and libva only copies their bytes.
        unsafe {
            self.copied(
                context,
                kind,
                ptr::from_ref(parameters).cast(),
                size_of::<T>(),
            )
        }
    }

    pub(super) fn regions(&self, context: Id, regions: &[RegionQuality]) -> Result<Id, Status> {
        let buffer = RegionBuffer {
            kind: REGION_QUALITY,
            parameters: Regions {
                count: unsigned(regions.len())?,
                maximum: 51,
                minimum: -51,
                padding: [0; 2],
                regions: regions.as_ptr(),
                flags: 1,
                reserved: [0; 4],
            },
        };
        self.create_parameters(context, MISC, &buffer)
    }

    /// # Safety
    ///
    /// `data` must point at `size` bytes that stay valid for the call.
    unsafe fn copied(
        &self,
        context: Id,
        kind: c_int,
        data: *const c_void,
        size: usize,
    ) -> Result<Id, Status> {
        let mut buffer = NO_ID;
        // SAFETY: the caller keeps `size` bytes at `data` valid, and libva copies them.
        checked(unsafe {
            (self.library.create_buffer)(
                self.handle,
                context,
                kind,
                unsigned(size)?,
                1,
                data.cast_mut(),
                &raw mut buffer,
            )
        })?;
        Ok(buffer)
    }

    pub(super) fn destroy_buffer(&self, buffer: Id) {
        // SAFETY: the buffer belongs to this display.
        unsafe { (self.library.destroy_buffer)(self.handle, buffer) };
    }

    fn mapped<R>(&self, buffer: Id, use_data: impl FnOnce(*mut c_void) -> R) -> Result<R, Status> {
        let mut data = ptr::null_mut();
        // SAFETY: the buffer belongs to this display.
        checked(unsafe { (self.library.map_buffer)(self.handle, buffer, &raw mut data) })?;
        let result = (!data.is_null()).then(|| use_data(data));
        // SAFETY: the buffer was mapped above.
        checked(unsafe { (self.library.unmap_buffer)(self.handle, buffer) })?;
        result.ok_or(OUT_OF_RANGE)
    }

    pub(super) fn read_coded(&self, buffer: Id) -> Result<Vec<u8>, Status> {
        self.mapped(buffer, |data| {
            // SAFETY: the driver owns the segments and their bytes until unmap.
            unsafe { coded_bytes(data.cast()) }
        })?
    }

    pub(super) fn derive_image(&self, surface: Id) -> Result<Image, Status> {
        let mut image = Image::default();
        // SAFETY: the surface belongs to this display, and the out pointer is valid.
        checked(unsafe { (self.library.derive_image)(self.handle, surface, &raw mut image) })?;
        Ok(image)
    }

    pub(super) fn destroy_image(&self, image: &Image) {
        // SAFETY: the image belongs to this display.
        unsafe { (self.library.destroy_image)(self.handle, image.id) };
    }

    pub(super) fn write(
        &self,
        image: &Image,
        (width, height): (usize, usize),
        bgra: &[u8],
    ) -> Result<(), Status> {
        let row = width * 4;
        let (pitch, offset) = (image.pitches[0] as usize, image.offsets[0] as usize);
        let end = offset + pitch * height.saturating_sub(1) + row;
        if pitch < row || bgra.len() < row * height || end > image.data_size as usize {
            return Err(OUT_OF_RANGE);
        }
        self.mapped(image.buffer, |data| {
            let data = data.cast::<u8>();
            for (index, source) in bgra.chunks_exact(row).take(height).enumerate() {
                // SAFETY: the image's data holds every row, as checked above.
                unsafe {
                    data.add(offset + index * pitch)
                        .copy_from_nonoverlapping(source.as_ptr(), row);
                }
            }
        })
    }

    pub(super) fn render(&self, context: Id, target: Id, buffers: &[Id]) -> Result<(), Status> {
        let count = int(buffers.len())?;
        // SAFETY: the context, target and buffers are this display's; libva only reads the list.
        unsafe {
            checked((self.library.begin_picture)(self.handle, context, target))?;
            checked((self.library.render_picture)(
                self.handle,
                context,
                buffers.as_ptr().cast_mut(),
                count,
            ))?;
            checked((self.library.end_picture)(self.handle, context))
        }
    }

    pub(super) fn sync(&self, surface: Id) -> Result<(), Status> {
        // SAFETY: the surface belongs to this display.
        checked(unsafe { (self.library.sync_surface)(self.handle, surface) })
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        // SAFETY: nothing uses the display after this.
        unsafe { (self.library.terminate)(self.handle) };
    }
}

pub(crate) struct Surface {
    display: Arc<Display>,
    id: Id,
    size: (usize, usize),
}

impl Surface {
    pub(super) fn new(
        display: &Arc<Display>,
        format: u32,
        fourcc: u32,
        size: (usize, usize),
    ) -> Result<Self, Status> {
        let [id] = display.create_surfaces(format, fourcc, size)?;
        Ok(Self {
            display: Arc::clone(display),
            id,
            size,
        })
    }

    pub(super) fn nv12(display: &Arc<Display>, size: (usize, usize)) -> Result<Self, Status> {
        Self::new(display, FORMAT_YUV420, FOURCC_NV12, size)
    }

    pub(super) fn import(display: &Arc<Display>, buffer: &Dmabuf<'_>) -> Result<Self, Status> {
        Ok(Self {
            display: Arc::clone(display),
            id: display.import(buffer)?,
            size: (buffer.width as usize, buffer.height as usize),
        })
    }

    pub(super) fn read_bgra<T>(
        &self,
        rect: Rectangle,
        read: impl FnOnce(&[u8], usize) -> Option<T>,
    ) -> Option<T> {
        let image = self.display.derive_image(self.id).ok()?;
        let result = self.display.mapped(image.buffer, |data| {
            let x = usize::try_from(rect.x).ok()?;
            let y = usize::try_from(rect.y).ok()?;
            let w = usize::from(rect.width);
            let h = usize::from(rect.height);
            let pitch = image.pitches[0] as usize;
            let offset = image.offsets[0] as usize + y * pitch + x * 4;
            let length = h.checked_sub(1)? * pitch + w * 4;
            // vaDeriveImage maps the imported bytes directly. Intel reports
            // the DRM word order (XRGB) for a little-endian BGRX plane.
            if image.planes != 1
                || image.format.bits_per_pixel != 32
                || !matches!(image.format.fourcc, FOURCC_BGRX | FOURCC_XRGB)
                || x + w > usize::from(image.width)
                || y + h > usize::from(image.height)
                || (x + w) * 4 > pitch
                || offset + length > image.data_size as usize
            {
                return None;
            }
            // SAFETY: the crop fits this mapped plane and read cannot keep the slice.
            let bytes =
                unsafe { std::slice::from_raw_parts(data.cast::<u8>().add(offset), length) };
            read(bytes, pitch)
        });
        self.display.destroy_image(&image);
        result.ok().flatten()
    }

    pub(super) const fn id(&self) -> Id {
        self.id
    }

    pub(super) const fn size(&self) -> (usize, usize) {
        self.size
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.display.destroy_surfaces(&mut [self.id]);
    }
}
