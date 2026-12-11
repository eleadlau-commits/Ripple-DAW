//! ARA 2 (Celemony's Audio Random Access) for Ripple: the C API ([`sys`], generated from
//! `ARAInterface.h`) and the VST3 interfaces that carry it (`ARAVST3.h`): [`IMainFactory`],
//! [`IPlugInEntryPoint`] and [`IPlugInEntryPoint2`], usable both to call a plug-in (the host,
//! `ripple-vst3`) and to implement one (the test plug-in, `ripple-testara`).
//!
//! The headers are Apache-2.0 (Celemony Software GmbH); see THIRD_PARTY.md and
//! LICENSE-ARA_API.txt.

#![allow(non_upper_case_globals, non_camel_case_types, non_snake_case)]
// The interfaces mirror the C++ ones: their methods are as unsafe as calling the plug-in is.
#![allow(clippy::missing_safety_doc)]

#[rustfmt::skip]
#[allow(clippy::all, dead_code)]
pub mod sys;

use std::ffi::c_void;
use sys::{
    ARADocumentControllerRef, ARAFactory, ARAPlugInExtensionInstance, ARAPlugInInstanceRoleFlags,
};
use vst3::com_scrape_types::{
    Class, Construct, Guid, Header, Inherits, SmartPtr, Unknown, Wrapper,
};
use vst3::Steinberg::{kResultOk, FUnknown, FUnknownVtbl, TUID};
use vst3::{uid, Interface};

/// The VST3 class category of a module's ARA factory class (`kARAMainFactoryClass`).
pub const MAIN_FACTORY_CLASS: &str = "ARA Main Factory Class";

/// The generation of the API Ripple asks for: ARA 2.0 final (playback renderer roles,
/// partial persistence with `restoreObjectsFromArchive` / `storeObjectsToArchive`).
pub const API_GENERATION: sys::ARAAPIGeneration = sys::kARAAPIGeneration_2_0_Final;

/// All three plug-in instance roles.
pub const ALL_ROLES: ARAPlugInInstanceRoleFlags =
    sys::kARAPlaybackRendererRole | sys::kARAEditorRendererRole | sys::kARAEditorViewRole;

const fn guid(t: TUID) -> Guid {
    let mut g = [0u8; 16];
    let mut i = 0;
    while i < 16 {
        g[i] = t[i] as u8;
        i += 1;
    }
    g
}

unsafe fn query(this: *mut c_void, iid: &Guid) -> Option<*mut c_void> {
    let ptr = this as *mut FUnknown;
    let mut obj = std::ptr::null_mut();
    (((*(*ptr).vtbl).queryInterface)(ptr, iid.as_ptr() as *const TUID, &mut obj) == kResultOk)
        .then_some(obj)
}

unsafe fn add_ref(this: *mut c_void) -> usize {
    let ptr = this as *mut FUnknown;
    ((*(*ptr).vtbl).addRef)(ptr) as usize
}

unsafe fn release(this: *mut c_void) -> usize {
    let ptr = this as *mut FUnknown;
    ((*(*ptr).vtbl).release)(ptr) as usize
}

/// Implements the COM plumbing the `vst3` crate's own interfaces have.
macro_rules! com_interface {
    ($name:ident, $vtbl:ident, $iid:expr) => {
        unsafe impl Send for $name {}
        unsafe impl Sync for $name {}
        unsafe impl Inherits<FUnknown> for $name {}
        impl Unknown for $name {
            unsafe fn query_interface(this: *mut Self, iid: &Guid) -> Option<*mut c_void> {
                query(this as *mut c_void, iid)
            }
            unsafe fn add_ref(this: *mut Self) -> usize {
                add_ref(this as *mut c_void)
            }
            unsafe fn release(this: *mut Self) -> usize {
                release(this as *mut c_void)
            }
        }
        unsafe impl Interface for $name {
            type Vtbl = $vtbl;
            const IID: Guid = guid($iid);
            fn inherits(iid: &Guid) -> bool {
                iid == &Self::IID || FUnknown::inherits(iid)
            }
        }
    };
}

/// `ARA::IMainFactory`: a module's ARA factory, from its class of category
/// [`MAIN_FACTORY_CLASS`].
#[repr(C)]
#[derive(Copy, Clone)]
pub struct IMainFactory {
    pub vtbl: *const IMainFactoryVtbl,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct IMainFactoryVtbl {
    pub base: FUnknownVtbl,
    pub getFactory: unsafe extern "system" fn(this: *mut IMainFactory) -> *const ARAFactory,
}

com_interface!(
    IMainFactory,
    IMainFactoryVtbl,
    uid(0xDB2A1669, 0xFAFD42A5, 0xA82F864F, 0x7B6872EA)
);

pub trait IMainFactoryTrait {
    unsafe fn getFactory(&self) -> *const ARAFactory;
}

impl<P> IMainFactoryTrait for P
where
    P: SmartPtr,
    P::Target: Inherits<IMainFactory>,
{
    unsafe fn getFactory(&self) -> *const ARAFactory {
        let ptr = self.ptr() as *mut IMainFactory;
        ((*(*ptr).vtbl).getFactory)(ptr)
    }
}

impl IMainFactory {
    const fn make_vtbl<C, W, const OFFSET: isize>() -> IMainFactoryVtbl
    where
        C: IMainFactoryTrait + Class,
        W: Wrapper<C>,
    {
        unsafe extern "system" fn getFactory<C, W, const OFFSET: isize>(
            this: *mut IMainFactory,
        ) -> *const ARAFactory
        where
            C: IMainFactoryTrait + Class,
            W: Wrapper<C>,
        {
            let header = (this as *mut u8).offset(-OFFSET) as *mut Header<C>;
            (*W::data_from_header(header)).getFactory()
        }
        IMainFactoryVtbl {
            base: FUnknown::make_vtbl::<C, W, OFFSET>(),
            getFactory: getFactory::<C, W, OFFSET>,
        }
    }
}

unsafe impl<C, W, const OFFSET: isize> Construct<C, W, OFFSET> for IMainFactory
where
    C: IMainFactoryTrait + Class,
    W: Wrapper<C>,
{
    const OBJ: Self = IMainFactory {
        vtbl: &Self::make_vtbl::<C, W, OFFSET>(),
    };
}

/// `ARA::IPlugInEntryPoint` (ARA 1): the plug-in instance's way into ARA.
#[repr(C)]
#[derive(Copy, Clone)]
pub struct IPlugInEntryPoint {
    pub vtbl: *const IPlugInEntryPointVtbl,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct IPlugInEntryPointVtbl {
    pub base: FUnknownVtbl,
    pub getFactory: unsafe extern "system" fn(this: *mut IPlugInEntryPoint) -> *const ARAFactory,
    pub bindToDocumentController: unsafe extern "system" fn(
        this: *mut IPlugInEntryPoint,
        documentControllerRef: ARADocumentControllerRef,
    )
        -> *const ARAPlugInExtensionInstance,
}

com_interface!(
    IPlugInEntryPoint,
    IPlugInEntryPointVtbl,
    uid(0x12814E54, 0xA1CE4076, 0x82B96813, 0x16950BD6)
);

pub trait IPlugInEntryPointTrait {
    unsafe fn getFactory(&self) -> *const ARAFactory;
    unsafe fn bindToDocumentController(
        &self,
        documentControllerRef: ARADocumentControllerRef,
    ) -> *const ARAPlugInExtensionInstance;
}

impl<P> IPlugInEntryPointTrait for P
where
    P: SmartPtr,
    P::Target: Inherits<IPlugInEntryPoint>,
{
    unsafe fn getFactory(&self) -> *const ARAFactory {
        let ptr = self.ptr() as *mut IPlugInEntryPoint;
        ((*(*ptr).vtbl).getFactory)(ptr)
    }
    unsafe fn bindToDocumentController(
        &self,
        dc: ARADocumentControllerRef,
    ) -> *const ARAPlugInExtensionInstance {
        let ptr = self.ptr() as *mut IPlugInEntryPoint;
        ((*(*ptr).vtbl).bindToDocumentController)(ptr, dc)
    }
}

impl IPlugInEntryPoint {
    const fn make_vtbl<C, W, const OFFSET: isize>() -> IPlugInEntryPointVtbl
    where
        C: IPlugInEntryPointTrait + Class,
        W: Wrapper<C>,
    {
        unsafe extern "system" fn getFactory<C, W, const OFFSET: isize>(
            this: *mut IPlugInEntryPoint,
        ) -> *const ARAFactory
        where
            C: IPlugInEntryPointTrait + Class,
            W: Wrapper<C>,
        {
            let header = (this as *mut u8).offset(-OFFSET) as *mut Header<C>;
            (*W::data_from_header(header)).getFactory()
        }
        unsafe extern "system" fn bind<C, W, const OFFSET: isize>(
            this: *mut IPlugInEntryPoint,
            dc: ARADocumentControllerRef,
        ) -> *const ARAPlugInExtensionInstance
        where
            C: IPlugInEntryPointTrait + Class,
            W: Wrapper<C>,
        {
            let header = (this as *mut u8).offset(-OFFSET) as *mut Header<C>;
            (*W::data_from_header(header)).bindToDocumentController(dc)
        }
        IPlugInEntryPointVtbl {
            base: FUnknown::make_vtbl::<C, W, OFFSET>(),
            getFactory: getFactory::<C, W, OFFSET>,
            bindToDocumentController: bind::<C, W, OFFSET>,
        }
    }
}

unsafe impl<C, W, const OFFSET: isize> Construct<C, W, OFFSET> for IPlugInEntryPoint
where
    C: IPlugInEntryPointTrait + Class,
    W: Wrapper<C>,
{
    const OBJ: Self = IPlugInEntryPoint {
        vtbl: &Self::make_vtbl::<C, W, OFFSET>(),
    };
}

/// `ARA::IPlugInEntryPoint2` (ARA 2): binding with explicit roles.
#[repr(C)]
#[derive(Copy, Clone)]
pub struct IPlugInEntryPoint2 {
    pub vtbl: *const IPlugInEntryPoint2Vtbl,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct IPlugInEntryPoint2Vtbl {
    pub base: FUnknownVtbl,
    pub bindToDocumentControllerWithRoles:
        unsafe extern "system" fn(
            this: *mut IPlugInEntryPoint2,
            documentControllerRef: ARADocumentControllerRef,
            knownRoles: ARAPlugInInstanceRoleFlags,
            assignedRoles: ARAPlugInInstanceRoleFlags,
        ) -> *const ARAPlugInExtensionInstance,
}

com_interface!(
    IPlugInEntryPoint2,
    IPlugInEntryPoint2Vtbl,
    uid(0xCD9A5913, 0xC9EB46D7, 0x96CA53AD, 0xD1DB89F5)
);

pub trait IPlugInEntryPoint2Trait {
    unsafe fn bindToDocumentControllerWithRoles(
        &self,
        documentControllerRef: ARADocumentControllerRef,
        knownRoles: ARAPlugInInstanceRoleFlags,
        assignedRoles: ARAPlugInInstanceRoleFlags,
    ) -> *const ARAPlugInExtensionInstance;
}

impl<P> IPlugInEntryPoint2Trait for P
where
    P: SmartPtr,
    P::Target: Inherits<IPlugInEntryPoint2>,
{
    unsafe fn bindToDocumentControllerWithRoles(
        &self,
        dc: ARADocumentControllerRef,
        known: ARAPlugInInstanceRoleFlags,
        assigned: ARAPlugInInstanceRoleFlags,
    ) -> *const ARAPlugInExtensionInstance {
        let ptr = self.ptr() as *mut IPlugInEntryPoint2;
        ((*(*ptr).vtbl).bindToDocumentControllerWithRoles)(ptr, dc, known, assigned)
    }
}

impl IPlugInEntryPoint2 {
    const fn make_vtbl<C, W, const OFFSET: isize>() -> IPlugInEntryPoint2Vtbl
    where
        C: IPlugInEntryPoint2Trait + Class,
        W: Wrapper<C>,
    {
        unsafe extern "system" fn bind<C, W, const OFFSET: isize>(
            this: *mut IPlugInEntryPoint2,
            dc: ARADocumentControllerRef,
            known: ARAPlugInInstanceRoleFlags,
            assigned: ARAPlugInInstanceRoleFlags,
        ) -> *const ARAPlugInExtensionInstance
        where
            C: IPlugInEntryPoint2Trait + Class,
            W: Wrapper<C>,
        {
            let header = (this as *mut u8).offset(-OFFSET) as *mut Header<C>;
            (*W::data_from_header(header)).bindToDocumentControllerWithRoles(dc, known, assigned)
        }
        IPlugInEntryPoint2Vtbl {
            base: FUnknown::make_vtbl::<C, W, OFFSET>(),
            bindToDocumentControllerWithRoles: bind::<C, W, OFFSET>,
        }
    }
}

unsafe impl<C, W, const OFFSET: isize> Construct<C, W, OFFSET> for IPlugInEntryPoint2
where
    C: IPlugInEntryPoint2Trait + Class,
    W: Wrapper<C>,
{
    const OBJ: Self = IPlugInEntryPoint2 {
        vtbl: &Self::make_vtbl::<C, W, OFFSET>(),
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_structs_have_the_headers_sizes() {
        // The header's "min size" constants are the offset of each struct's last required
        // member plus its size: with 1-byte packing, the struct is at least that big.
        use std::mem::size_of;
        assert!(size_of::<sys::ARAFactory>() >= sys::kARAFactoryMinSize as usize);
        assert_eq!(
            size_of::<sys::ARADocumentControllerHostInstance>(),
            sys::kARADocumentControllerHostInstanceMinSize as usize
        );
        assert_eq!(
            size_of::<sys::ARAAudioSourceProperties>(),
            8 + 8 + 8 + 8 + 8 + 4 + 4 + 4 + 8
        );
        assert_eq!(
            size_of::<sys::ARAPlaybackRegionProperties>(),
            8 + 4 + 8 * 4 + 8 * 4
        );
    }

    #[test]
    fn interface_ids_are_the_headers() {
        // DECLARE_CLASS_IID (IPlugInEntryPoint2, 0xCD9A5913, ...) in COM byte order on Windows,
        // as written elsewhere.
        let g = IPlugInEntryPoint2::IID;
        if cfg!(windows) {
            assert_eq!(&g[..4], &[0x13, 0x59, 0x9A, 0xCD]);
        } else {
            assert_eq!(&g[..4], &[0xCD, 0x9A, 0x59, 0x13]);
        }
        assert_ne!(IMainFactory::IID, IPlugInEntryPoint::IID);
    }
}
