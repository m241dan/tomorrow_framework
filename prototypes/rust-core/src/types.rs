//! How the core handles a value whose type it doesn't know.
use std::{mem::ManuallyDrop, ptr, slice, str};

/// Largest `Raw` description of a message with strings or lists.
pub const MAX_RAW: usize = 256;

/// Everything the core needs to store, move, drop and convert one type. C++ has the same struct.
#[repr(C)]
pub struct TypeOps {
    /// Equal for the same message in both languages.
    pub schema_id: u64,
    /// Equal only when the bytes in memory mean the same thing.
    pub repr_id: u64,
    pub name: *const u8,
    pub name_len: usize,
    pub size: usize,
    pub align: usize,
    /// Moves the value and ends the source. Null means copying the bytes is enough.
    pub relocate: Option<unsafe extern "C" fn(*mut u8, *mut u8)>,
    pub drop: Option<unsafe extern "C" fn(*mut u8)>,
    /// Writes a `Raw` that points into the value.
    pub raw: Option<unsafe extern "C" fn(*const u8, *mut u8)>,
    /// Builds a value from another language's `Raw`. Returns false for data this language can't hold.
    pub own: Option<unsafe extern "C" fn(*const u8, *mut u8) -> bool>,
}
// SAFETY: only constant data and function pointers.
unsafe impl Send for TypeOps {}
unsafe impl Sync for TypeOps {}

impl TypeOps {
    pub const fn flat<T: Copy>(id: u64, name: &'static str) -> Self {
        TypeOps {
            schema_id: id,
            repr_id: id,
            name: name.as_ptr(),
            name_len: name.len(),
            size: size_of::<T>(),
            align: align_of::<T>(),
            relocate: None,
            drop: None,
            raw: None,
            own: None,
        }
    }
    pub const fn owning<T: Convert>(id: u64, repr: u64, name: &'static str) -> Self {
        TypeOps {
            schema_id: id,
            repr_id: repr,
            name: name.as_ptr(),
            name_len: name.len(),
            size: size_of::<T>(),
            align: align_of::<T>(),
            relocate: None,
            drop: Some(drop_erased::<T>),
            raw: Some(raw_erased::<T>),
            own: Some(own_erased::<T>),
        }
    }
    /// A type only Rust modules use.
    pub const fn local<T: Send + 'static>(name: &'static str) -> Self {
        let id = fnv(name.as_bytes(), fnv(b"rust-only:", FNV_START));
        TypeOps {
            schema_id: id,
            repr_id: id,
            name: name.as_ptr(),
            name_len: name.len(),
            size: size_of::<T>(),
            align: align_of::<T>(),
            relocate: None,
            drop: Some(drop_erased::<T>),
            raw: None,
            own: None,
        }
    }
    pub fn name(&self) -> &str {
        // SAFETY: both languages fill this from a string literal.
        unsafe { str::from_utf8_unchecked(slice::from_raw_parts(self.name, self.name_len)) }
    }
}

pub const FNV_START: u64 = 0xcbf29ce484222325;
pub const fn fnv(bytes: &[u8], start: u64) -> u64 {
    let (mut h, mut i) = (start, 0);
    while i < bytes.len() {
        h = (h ^ bytes[i] as u64).wrapping_mul(0x100000001b3);
        i += 1;
    }
    h
}

unsafe extern "C" fn drop_erased<T>(p: *mut u8) {
    unsafe { ptr::drop_in_place(p.cast::<T>()) }
}
unsafe extern "C" fn raw_erased<T: Convert>(p: *const u8, out: *mut u8) {
    unsafe { out.cast::<T::Raw>().write(T::raw(&*p.cast::<T>())) }
}
unsafe extern "C" fn own_erased<T: Convert>(raw: *const u8, out: *mut u8) -> bool {
    match unsafe { T::own(&*raw.cast::<T::Raw>()) } {
        Some(v) => {
            unsafe { out.cast::<T>().write(v) };
            true
        }
        None => false,
    }
}

/// # Safety
/// `OPS` must describe `Self`.
pub unsafe trait Message: Send + 'static {
    const OPS: &'static TypeOps;
}

/// # Safety
/// `raw` must describe the value, and the layout of `Raw` must match C++.
pub unsafe trait Convert: Message + Sized {
    type Raw;
    type Ref<'a>;
    fn raw(v: &Self) -> Self::Raw;
    /// # Safety
    /// The pointers in `raw` must be valid.
    unsafe fn own(raw: &Self::Raw) -> Option<Self>;
    /// # Safety
    /// The pointers in `raw` must stay valid for `'a`.
    unsafe fn borrow<'a>(raw: &Self::Raw) -> Option<Self::Ref<'a>>;
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RawSlice {
    ptr: *const u8,
    len: usize,
}
impl RawSlice {
    pub fn of<T>(s: &impl AsRef<[T]>) -> Self {
        let s = s.as_ref();
        RawSlice {
            ptr: s.as_ptr().cast(),
            len: s.len(),
        }
    }
    unsafe fn bytes<'a>(&self) -> &'a [u8] {
        unsafe { self.slice::<u8>() }
    }
    /// # Safety
    /// See `Convert::borrow`.
    pub unsafe fn slice<'a, T>(&self) -> &'a [T] {
        if self.len == 0 {
            return &[];
        } // C++ may give a null pointer here
        unsafe { slice::from_raw_parts(self.ptr.cast(), self.len) }
    }
    /// A C++ string can hold any bytes, so this checks for UTF-8.
    /// # Safety
    /// See `Convert::borrow`.
    pub unsafe fn str<'a>(&self) -> Option<&'a str> {
        str::from_utf8(unsafe { self.bytes() }).ok()
    }
}

macro_rules! scalar { ($($t:ty),*) => { $(unsafe impl Message for $t {
    const OPS: &'static TypeOps = &TypeOps::flat::<$t>(fnv(stringify!($t).as_bytes(), FNV_START), stringify!($t));
})* } }
scalar!(u64, i64, u32, i32, f64);

const STRING_ID: u64 = fnv(b"string", FNV_START);
unsafe impl Message for String {
    const OPS: &'static TypeOps = &TypeOps::owning::<String>(STRING_ID, fnv(b"rust:string", FNV_START), "string");
}
unsafe impl Convert for String {
    type Raw = RawSlice;
    type Ref<'a> = &'a str;
    fn raw(v: &Self) -> RawSlice {
        RawSlice::of(&v.as_bytes())
    }
    unsafe fn own(raw: &RawSlice) -> Option<Self> {
        unsafe { raw.str() }.map(str::to_owned)
    }
    unsafe fn borrow<'a>(raw: &RawSlice) -> Option<&'a str> {
        unsafe { raw.str() }
    }
}

include!(concat!(env!("OUT_DIR"), "/messages.rs"));

/// Uninitialized, aligned memory for one value of a type known only at runtime.
pub struct Slot {
    ptr: *mut u8,
    ops: &'static TypeOps,
    live: bool,
}
// SAFETY: message types can move between threads, and a shared Slot only hands out its address.
unsafe impl Send for Slot {}
unsafe impl Sync for Slot {}
impl Slot {
    pub fn new(ops: &'static TypeOps) -> Self {
        let layout = std::alloc::Layout::from_size_align(ops.size.max(1), ops.align).unwrap();
        let ptr = unsafe { std::alloc::alloc(layout) };
        assert!(!ptr.is_null());
        Slot { ptr, ops, live: false }
    }
    pub fn ptr(&self) -> *mut u8 {
        self.ptr
    }
    pub fn set_live(&mut self) {
        self.live = true;
    }
    pub fn clear(&mut self) {
        if std::mem::take(&mut self.live)
            && let Some(d) = self.ops.drop
        {
            unsafe { d(self.ptr) }
        }
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        self.clear();
        unsafe {
            std::alloc::dealloc(
                self.ptr,
                std::alloc::Layout::from_size_align(self.ops.size.max(1), self.ops.align).unwrap(),
            )
        }
    }
}

/// Moves a value of the described type and ends the source.
/// # Safety
/// `src` holds a live value and `dst` has room for one.
pub unsafe fn relocate(ops: &TypeOps, src: *mut u8, dst: *mut u8) {
    match ops.relocate {
        Some(f) => unsafe { f(src, dst) },
        None => unsafe { ptr::copy_nonoverlapping(src, dst, ops.size) },
    }
}

pub type Held<T> = ManuallyDrop<T>;
