//! The values a declaration states in associated constants, read by
//! evaluating them as the compiler does.

use rustc_abi::{HasDataLayout, Size};
use rustc_middle::mir::interpret::{alloc_range, AllocId, ConstAllocation, GlobalAlloc};
use rustc_middle::mir::ConstValue;
use rustc_middle::ty::{self, GenericArgsRef, TyCtxt};
use rustc_span::def_id::DefId;
use rustc_span::DUMMY_SP;

use crate::paths::def_path;

/// Evaluates the associated constant `item` of a trait for `args`, the
/// implementing type first: the impl's own value, or the trait's default when
/// the impl leaves it out.
fn eval<'tcx>(
    tcx: TyCtxt<'tcx>,
    typing_env: ty::TypingEnv<'tcx>,
    item: DefId,
    args: GenericArgsRef<'tcx>,
) -> Result<ConstValue, String> {
    let unresolved = || format!("{} could not be resolved", def_path(tcx, item));
    let instance = ty::Instance::try_resolve(tcx, typing_env, item, args)
        .map_err(|_| unresolved())?
        .ok_or_else(unresolved)?;
    tcx.const_eval_instance(typing_env, instance, DUMMY_SP)
        .map_err(|error| format!("{} could not be evaluated: {error:?}", def_path(tcx, item)))
}

/// A `u32` constant, such as `REVISION`.
pub fn eval_u32<'tcx>(
    tcx: TyCtxt<'tcx>,
    typing_env: ty::TypingEnv<'tcx>,
    item: DefId,
    args: GenericArgsRef<'tcx>,
) -> Result<u32, String> {
    eval(tcx, typing_env, item, args)?
        .try_to_scalar_int()
        .map(|value| value.to_u32())
        .ok_or_else(|| format!("{} is not an integer", def_path(tcx, item)))
}

/// A constant that is a reference to a `str`, or to a type that is one with
/// `#[repr(transparent)]`, such as `&'static EventType`.
pub fn eval_str_ref<'tcx>(
    tcx: TyCtxt<'tcx>,
    typing_env: ty::TypingEnv<'tcx>,
    item: DefId,
    args: GenericArgsRef<'tcx>,
) -> Result<String, String> {
    let read = match eval(tcx, typing_env, item, args)? {
        ConstValue::Slice { alloc_id, meta } => {
            memory(tcx, alloc_id).and_then(|data| text(data, Size::ZERO, meta))
        }
        ConstValue::Indirect { alloc_id, offset } => read_str_pointer(tcx, alloc_id, offset),
        ConstValue::Scalar(_) | ConstValue::ZeroSized => None,
    };
    read.ok_or_else(|| format!("{} is not a string", def_path(tcx, item)))
}

/// A constant of a struct whose one field is a `&'static str`, such as
/// `MediaType`.
pub fn eval_str_newtype<'tcx>(
    tcx: TyCtxt<'tcx>,
    typing_env: ty::TypingEnv<'tcx>,
    item: DefId,
    args: GenericArgsRef<'tcx>,
) -> Result<String, String> {
    let not_a_string = || format!("{} does not hold a string", def_path(tcx, item));
    let ConstValue::Indirect { alloc_id, offset } = eval(tcx, typing_env, item, args)? else {
        return Err(not_a_string());
    };
    let ty = tcx
        .type_of(item)
        .instantiate(tcx, args)
        .skip_normalization();
    let layout = tcx
        .layout_of(typing_env.as_query_input(ty))
        .map_err(|_| not_a_string())?;
    if layout.fields.count() != 1 {
        return Err(not_a_string());
    }
    read_str_pointer(tcx, alloc_id, offset + layout.fields.offset(0)).ok_or_else(not_a_string)
}

/// Reads the `(pointer, length)` of a `&str` stored at `offset`, and the bytes
/// it points to.
fn read_str_pointer(tcx: TyCtxt<'_>, alloc_id: AllocId, offset: Size) -> Option<String> {
    let holder = memory(tcx, alloc_id)?;
    let pointer_size = tcx.data_layout().pointer_size();
    let pointer = holder
        .inner()
        .read_scalar(&tcx, alloc_range(offset, pointer_size), true)
        .ok()?;
    let len = holder
        .inner()
        .read_scalar(
            &tcx,
            alloc_range(offset + pointer_size, pointer_size),
            false,
        )
        .ok()?
        .to_target_usize(&tcx)
        .discard_err()?;
    let (provenance, data_offset) = pointer.to_pointer(&tcx).into_raw_parts();
    let data = memory(tcx, provenance?.alloc_id())?;
    text(data, data_offset, len)
}

fn memory(tcx: TyCtxt<'_>, alloc_id: AllocId) -> Option<ConstAllocation<'_>> {
    match tcx.global_alloc(alloc_id) {
        GlobalAlloc::Memory(memory) => Some(memory),
        _ => None,
    }
}

fn text(data: ConstAllocation<'_>, offset: Size, len: u64) -> Option<String> {
    let start = offset.bytes_usize();
    let end = start.checked_add(usize::try_from(len).ok()?)?;
    if end > data.inner().len() {
        return None;
    }
    let bytes = data
        .inner()
        .inspect_with_uninit_and_ptr_outside_interpreter(start..end);
    String::from_utf8(bytes.to_vec()).ok()
}
