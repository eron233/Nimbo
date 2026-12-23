//! Direct, context-local Rust DOM bridge for checked-in scripts only.
//! Not Web IDL, not a security sandbox, and not exposed to web content.
use std::cell::RefCell;
use boa_engine::{Context, JsNativeError, JsResult, JsString, JsValue, NativeFunction, Source, js_string};
use nimbo_core::{dom::{self, Document}, raster::{self, Surface}, style::Sheet};
use crate::LabError;

const MAX_CALLS: u32 = 32;

struct State {
    document: Document,
    calls: u32,
}

fn error() -> boa_engine::JsError {
    JsNativeError::typ().with_message("Invalid laboratory DOM operation").into()
}

fn string_arg(args: &[JsValue], index: usize, max: usize) -> JsResult<String> {
    let s = args.get(index).and_then(JsValue::as_string).ok_or_else(error)?;
    if s.len() > max { return Err(error()); }
    let s = s.to_std_string().map_err(|_| error())?;
    if s.len() > max || s.contains('\0') { return Err(error()); }
    Ok(s)
}

fn with_state<T>(cx: &Context, operation: impl FnOnce(&mut Document) -> JsResult<T>) -> JsResult<T> {
    let state = cx.get_data::<RefCell<State>>().ok_or_else(error)?;
    let mut state = state.try_borrow_mut().map_err(|_| error())?;
    if state.calls >= MAX_CALLS { return Err(error()); }
    state.calls += 1;
    operation(&mut state.document)
}

fn get_text(_: &JsValue, args: &[JsValue], cx: &mut Context) -> JsResult<JsValue> {
    if args.len() != 1 { return Err(error()); }
    let id = string_arg(args,0,128)?;
    with_state(cx, |doc| {
        let text = doc.simple_text(&id).map_err(|_| error())?;
        Ok(JsString::from(text).into())
    })
}

fn set_text(_: &JsValue, args: &[JsValue], cx: &mut Context) -> JsResult<JsValue> {
    if args.len() != 2 { return Err(error()); }
    let id = string_arg(args,0,128)?;
    let value = string_arg(args,1,4096)?;
    with_state(cx, |doc| {
        doc.replace_simple_text(&id,&value).map_err(|_| error())?;
        Ok(JsValue::undefined())
    })
}

fn run(doc: &mut Document, script: &'static str) -> Result<(), LabError> {
    run_with(doc, script, |_| Ok(()))
}

pub(crate) fn run_with(
    doc: &mut Document,
    script: &'static str,
    register: impl FnOnce(&mut Context) -> Result<(), LabError>,
) -> Result<(), LabError> {
    // Context owns a staging copy; only a successful evaluation commits it.
    let mut cx = crate::context();
    cx.insert_data(RefCell::new(State { document: doc.clone(), calls: 0 }));
    cx.register_global_builtin_callable(js_string!("nimboGetText"),1,NativeFunction::from_fn_ptr(get_text))
        .map_err(|_| LabError::Script)?;
    cx.register_global_builtin_callable(js_string!("nimboSetText"),2,NativeFunction::from_fn_ptr(set_text))
        .map_err(|_| LabError::Script)?;
    register(&mut cx)?;
    cx.eval(Source::from_bytes(script)).map_err(|_| LabError::Script)?;
    let state = cx.get_data::<RefCell<State>>().ok_or(LabError::Document)?;
    *doc = state.try_borrow().map_err(|_| LabError::Document)?.document.clone();
    Ok(())
}

#[derive(Debug,Clone,Copy)]
pub enum Action { Increment, Reset }

pub struct DomLab { document: Document }

impl DomLab {
    pub fn new() -> Result<Self,LabError> {
        Ok(Self { document: dom::parse("<main><h1>DOM LAB</h1><p id='status'>0</p></main>")
            .map_err(|_| LabError::Document)? })
    }
    pub fn document(&self) -> &Document { &self.document }
    pub fn dispatch(&mut self, action: Action) -> Result<(),LabError> {
        let script = match action {
            Action::Increment => "nimboSetText('status', String(Number(nimboGetText('status')) + 1))",
            Action::Reset => "nimboSetText('status', '0')",
        };
        run(&mut self.document,script)
    }
    pub fn surface(&self) -> Result<Surface,LabError> {
        let sheet = Sheet::parse("main{padding:4px;background-color:#ffffff}h1{color:#2563eb;font-size:14px}p{margin:4px;color:#000000;font-size:14px}")
            .map_err(|_| LabError::Document)?;
        raster::document_scene(&self.document,&sheet,240,100).map_err(|_| LabError::Render)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn direct_native_get_and_set() {
        let mut lab = DomLab::new().unwrap();
        lab.dispatch(Action::Increment).unwrap();
        lab.dispatch(Action::Increment).unwrap();
        assert_eq!(lab.document().simple_text("status"),Ok("2"));
        lab.dispatch(Action::Reset).unwrap();
        assert_eq!(lab.document().simple_text("status"),Ok("0"));
    }
    #[test] fn native_bridge_changes_pixels_and_reset_restores() {
        let mut lab = DomLab::new().unwrap();
        let before = lab.surface().unwrap();
        lab.dispatch(Action::Increment).unwrap();
        assert_ne!(before.pixels(),lab.surface().unwrap().pixels());
        lab.dispatch(Action::Reset).unwrap();
        assert_eq!(before.pixels(),lab.surface().unwrap().pixels());
    }
    #[test] fn contexts_keep_documents_separate() {
        let mut a = DomLab::new().unwrap();
        let b = DomLab::new().unwrap();
        a.dispatch(Action::Increment).unwrap();
        assert_eq!(a.document().simple_text("status"),Ok("1"));
        assert_eq!(b.document().simple_text("status"),Ok("0"));
    }
    #[test] fn script_error_rolls_back_staged_document() {
        let mut lab = DomLab::new().unwrap();
        let before = lab.document.clone();
        assert_eq!(run(&mut lab.document,"nimboSetText('status','changed'); throw new Error('fixture')"),Err(LabError::Script));
        assert_eq!(lab.document,before);
    }
    #[test] fn wrong_types_and_missing_targets_are_rejected() {
        let mut lab = DomLab::new().unwrap();
        for script in ["nimboGetText(42)","nimboSetText('status',42)","nimboGetText('missing')","nimboSetText('status')"] {
            assert_eq!(run(&mut lab.document,script),Err(LabError::Script));
        }
        assert_eq!(lab.document().simple_text("status"),Ok("0"));
    }
    #[test] fn bridge_call_budget_rolls_back() {
        let mut lab = DomLab::new().unwrap();
        assert_eq!(run(&mut lab.document,"nimboSetText('status','changed'); for(let i=0;i<32;i++) nimboGetText('status')"),Err(LabError::Script));
        assert_eq!(lab.document().simple_text("status"),Ok("0"));
    }
    #[test] fn literal_text_not_markup() {
        let mut lab = DomLab::new().unwrap();
        let len = lab.document.len();
        run(&mut lab.document,"nimboSetText('status','<b>literal</b>')").unwrap();
        assert_eq!(lab.document().simple_text("status"),Ok("<b>literal</b>"));
        assert_eq!(lab.document.len(),len);
    }
    #[test] fn oversized_value_rejected() {
        let mut lab = DomLab::new().unwrap();
        assert_eq!(run(&mut lab.document,"nimboSetText('status','x'.repeat(4097))"),Err(LabError::Script));
        assert_eq!(lab.document().simple_text("status"),Ok("0"));
    }
}
