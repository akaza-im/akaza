unsafe extern "C" {
    // This method retain the object's reference count.n
    pub fn g_object_ref_sink(object: gpointer) -> gpointer;
    pub fn g_object_ref(object: gpointer) -> gpointer;
    pub fn g_object_unref(object: gpointer);

    /// `interval` ミリ秒ごとに、メインループから `function` を呼ぶ。
    /// `function` が 0 (FALSE) を返すと止まる。
    pub fn g_timeout_add(interval: guint, function: GSourceFunc, data: gpointer) -> guint;
}

pub type GSourceFunc = unsafe extern "C" fn(user_data: gpointer) -> gboolean;

pub type gchar = ::std::os::raw::c_char;
pub type guint = ::std::os::raw::c_uint;
pub type gboolean = ::std::os::raw::c_int;
pub type gsize = ::std::os::raw::c_ulong;
pub type gssize = ::std::os::raw::c_long;
pub type gint = ::std::os::raw::c_int;
pub type gpointer = *mut ::std::os::raw::c_void;

#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct GArray {
    pub data: *mut gchar,
    pub len: guint,
}
