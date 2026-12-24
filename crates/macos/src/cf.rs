//! Small helpers over `core-foundation` for reading untyped plist-like values.

use core_foundation::array::{CFArray, CFArrayGetTypeID};
use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::data::CFData;
use core_foundation::dictionary::{CFDictionary, CFDictionaryGetTypeID};
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;

/// Wraps a `Create`/`Copy` result, returning `None` for null.
///
/// # Safety
/// `raw` must be an owned (+1) CoreFoundation reference or null.
pub unsafe fn wrap_create(raw: core_foundation::base::CFTypeRef) -> Option<CFType> {
    if raw.is_null() {
        None
    } else {
        // SAFETY: the caller guarantees `raw` is an owned CF reference, so this takes ownership.
        Some(unsafe { CFType::wrap_under_create_rule(raw) })
    }
}

pub fn as_string(value: &CFType) -> Option<String> {
    value.downcast::<CFString>().map(|s| s.to_string())
}

pub fn as_i64(value: &CFType) -> Option<i64> {
    value.downcast::<CFNumber>().and_then(|n| n.to_i64())
}

pub fn as_f64(value: &CFType) -> Option<f64> {
    value.downcast::<CFNumber>().and_then(|n| n.to_f64())
}

pub fn as_bool(value: &CFType) -> Option<bool> {
    value.downcast::<CFBoolean>().map(bool::from)
}

pub fn as_bytes(value: &CFType) -> Option<Vec<u8>> {
    value.downcast::<CFData>().map(|d| d.bytes().to_vec())
}

/// Borrows a CFDictionary value (retained for the lifetime of the returned handle).
pub fn as_dict(value: &CFType) -> Option<CFDictionary<CFString, CFType>> {
    if value.type_of() != unsafe { CFDictionaryGetTypeID() } {
        return None;
    }
    // SAFETY: the type id matches CFDictionary; the get rule retains the reference.
    Some(unsafe { CFDictionary::wrap_under_get_rule(value.as_CFTypeRef() as _) })
}

/// Borrows a CFArray value (retained for the lifetime of the returned handle).
pub fn as_array(value: &CFType) -> Option<CFArray<CFType>> {
    if value.type_of() != unsafe { CFArrayGetTypeID() } {
        return None;
    }
    // SAFETY: the type id matches CFArray; the get rule retains the reference.
    Some(unsafe { CFArray::wrap_under_get_rule(value.as_CFTypeRef() as _) })
}

/// Looks up `key` in a dictionary with string keys.
pub fn dict_get(dict: &CFDictionary<CFString, CFType>, key: &str) -> Option<CFType> {
    dict.find(CFString::new(key)).map(|v| v.clone())
}
