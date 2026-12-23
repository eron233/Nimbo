//! Trusted embedded scripts only. This is not a sandbox or a browser JS runtime.
#![forbid(unsafe_code)]
pub mod bridge;
pub mod wasm;
use boa_engine::{Context, Source};
use nimbo_core::{dom::{self, Document}, raster::{self, Surface}, style::Sheet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabError { Script, WrongResult, Mutation, Document, Render, EventLimit, Inactive }

fn context() -> Context {
    let mut cx = Context::default();
    cx.runtime_limits_mut().set_loop_iteration_limit(1000);
    cx.runtime_limits_mut().set_recursion_limit(64);
    cx.runtime_limits_mut().set_stack_size_limit(4096);
    cx
}

// Not public: only checked-in scripts reach the interpreter.
fn evaluate(source: &'static str) -> Result<boa_engine::JsValue, LabError> {
    context().eval(Source::from_bytes(source)).map_err(|_| LabError::Script)
}

pub fn demo_document() -> Result<Document, LabError> {
    let mut doc = dom::parse("<main><p id='status'>WAITING</p></main>").map_err(|_| LabError::Document)?;
    let result = evaluate("const values = [1,2,3]; 'RESULT ' + values.reduce((a,b) => a+b, 0)")?;
    let text = result.as_string().ok_or(LabError::WrongResult)?.to_std_string_escaped();
    doc.replace_simple_text("status", &text).map_err(|_| LabError::Mutation)?;
    Ok(doc)
}

pub fn demo_surface() -> Result<Surface, LabError> {
    let doc = demo_document()?;
    let sheet = Sheet::parse("main{padding:4px;background-color:#ffffff}p{color:#000000;font-size:14px}").map_err(|_| LabError::Document)?;
    raster::document_scene(&doc, &sheet, 160, 64).map_err(|_| LabError::Render)
}

/// Host-originated synthetic events; not DOM EventTarget or real input events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event { Increment, Reset }

pub const MAX_EVENTS: u32 = 1000;

/// Each fixture owns its context and document. No external script entry point.
pub struct EventLab {
    context: Context,
    document: Document,
    count: u32,
    dispatched: u32,
    active: bool,
}

impl EventLab {
    pub fn new() -> Result<Self, LabError> {
        let mut context = context();
        context.eval(Source::from_bytes(
            "(() => { let count = 0; globalThis.fixtureEvent = kind => { if (kind === 'increment') count++; else if (kind === 'reset') count = 0; else throw new Error('unknown event'); return 'COUNT ' + count; }; })()"
        )).map_err(|_| LabError::Script)?;
        let document = dom::parse("<main><h1>EVENT LAB</h1><p id='status'>COUNT 0</p></main>")
            .map_err(|_| LabError::Document)?;
        Ok(Self { context, document, count: 0, dispatched: 0, active: true })
    }

    pub fn document(&self) -> &Document { &self.document }
    pub fn count(&self) -> u32 { self.count }
    pub fn dispatched(&self) -> u32 { self.dispatched }

    /// Validate the interpreter response before committing Rust-visible state.
    /// If a handler fails, retire the context: JS side effects cannot be rolled back.
    pub fn dispatch(&mut self, event: Event) -> Result<(), LabError> {
        if !self.active { return Err(LabError::Inactive); }
        if self.dispatched >= MAX_EVENTS { return Err(LabError::EventLimit); }
        let (source, expected) = match event {
            Event::Increment => ("fixtureEvent('increment')", self.count + 1),
            Event::Reset => ("fixtureEvent('reset')", 0),
        };
        let result = self.dispatch_inner(source, expected);
        if result.is_err() { self.active = false; }
        result
    }

    fn dispatch_inner(&mut self, source: &'static str, expected: u32) -> Result<(), LabError> {
        let value = self.context.eval(Source::from_bytes(source)).map_err(|_| LabError::Script)?;
        let text = value.as_string().ok_or(LabError::WrongResult)?.to_std_string_escaped();
        if text != format!("COUNT {expected}") { return Err(LabError::WrongResult); }
        self.document.replace_simple_text("status", &text).map_err(|_| LabError::Mutation)?;
        self.count = expected;
        self.dispatched += 1;
        Ok(())
    }

    pub fn surface(&self) -> Result<Surface, LabError> {
        let sheet = Sheet::parse("main{padding:4px;background-color:#ffffff}h1{color:#2563eb;font-size:14px}p{margin:4px;color:#000000;font-size:14px}")
            .map_err(|_| LabError::Document)?;
        raster::document_scene(&self.document,&sheet,240,100).map_err(|_| LabError::Render)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn arithmetic_and_closures() {
        assert_eq!(evaluate("const f = x => x * 2; f(21)").unwrap().as_number(), Some(42.0));
    }
    #[test] fn exceptions_are_errors() {
        assert!(matches!(evaluate("throw new Error('fixture')"), Err(LabError::Script)));
    }
    #[test] fn loop_limit_stops_local_fixture() {
        assert!(matches!(evaluate("let x=0; for(let i=0;i<2000;i++){x+=i}; x"), Err(LabError::Script)));
    }
    #[test] fn independent_contexts_do_not_share_globals() {
        evaluate("globalThis.fixtureValue = 12").unwrap();
        assert_eq!(evaluate("typeof fixtureValue === 'undefined'").unwrap().as_boolean(), Some(true));
    }
    #[test] fn no_browser_or_host_io_bindings() {
        assert_eq!(evaluate("typeof fetch === 'undefined' && typeof document === 'undefined' && typeof require === 'undefined'").unwrap().as_boolean(), Some(true));
    }
    #[test] fn script_result_updates_document_text() {
        assert_eq!(demo_document().unwrap().display_text(), "RESULT 6");
    }
    #[test] fn script_result_reaches_pixel_surface() {
        let surface = demo_surface().unwrap();
        // R first row: 11110, scale 2. The fifth column is white.
        assert_eq!(surface.pixel(4,4), Some(0));
        assert_eq!(surface.pixel(12,4), Some(0xffffff));
        let original = dom::parse("<main><p id='status'>WAITING</p></main>").unwrap();
        let sheet = Sheet::parse("main{padding:4px;background-color:#ffffff}p{color:#000000;font-size:14px}").unwrap();
        let before = raster::document_scene(&original,&sheet,160,64).unwrap();
        assert_ne!(before.pixels(),surface.pixels());
    }

    #[test] fn events_preserve_state_and_update_dom() {
        let mut lab = EventLab::new().unwrap();
        lab.dispatch(Event::Increment).unwrap();
        lab.dispatch(Event::Increment).unwrap();
        assert_eq!(lab.count(),2);
        assert_eq!(lab.dispatched(),2);
        assert_eq!(lab.document().display_text(),"EVENT LAB\r\nCOUNT 2");
        lab.dispatch(Event::Reset).unwrap();
        assert_eq!(lab.count(),0);
        assert_eq!(lab.dispatched(),3);
        assert!(lab.document().display_text().ends_with("COUNT 0"));
    }

    #[test] fn event_contexts_are_independent() {
        let mut a = EventLab::new().unwrap();
        let mut b = EventLab::new().unwrap();
        a.dispatch(Event::Increment).unwrap();
        a.dispatch(Event::Increment).unwrap();
        b.dispatch(Event::Increment).unwrap();
        assert_eq!((a.count(),b.count()),(2,1));
        assert!(a.document().display_text().ends_with("COUNT 2"));
        assert!(b.document().display_text().ends_with("COUNT 1"));
    }

    #[test] fn event_updates_raster_and_reset_restores_it() {
        let mut lab = EventLab::new().unwrap();
        let before = lab.surface().unwrap();
        lab.dispatch(Event::Increment).unwrap();
        assert_ne!(before.pixels(),lab.surface().unwrap().pixels());
        lab.dispatch(Event::Reset).unwrap();
        assert_eq!(before.pixels(),lab.surface().unwrap().pixels());
    }

    #[test] fn bad_response_retires_context_without_dom_mutation() {
        let mut lab = EventLab::new().unwrap();
        lab.context.eval(Source::from_bytes("globalThis.fixtureEvent = () => 'WRONG'")).unwrap();
        let before = lab.document().clone();
        assert_eq!(lab.dispatch(Event::Increment),Err(LabError::WrongResult));
        assert_eq!(lab.document(),&before);
        assert_eq!(lab.count(),0);
        assert_eq!(lab.dispatched(),0);
        assert_eq!(lab.dispatch(Event::Reset),Err(LabError::Inactive));
    }

    #[test] fn throwing_handler_retires_context() {
        let mut lab = EventLab::new().unwrap();
        lab.context.eval(Source::from_bytes("globalThis.fixtureEvent = () => { throw new Error('fixture'); }")).unwrap();
        assert_eq!(lab.dispatch(Event::Increment),Err(LabError::Script));
        assert_eq!(lab.dispatch(Event::Increment),Err(LabError::Inactive));
        assert_eq!(lab.count(),0);
    }

    #[test] fn dispatch_budget_is_checked_before_running_handler() {
        let mut lab = EventLab::new().unwrap();
        lab.dispatched = MAX_EVENTS;
        assert_eq!(lab.dispatch(Event::Increment),Err(LabError::EventLimit));
        assert_eq!(lab.count(),0);
        assert!(lab.document().display_text().ends_with("COUNT 0"));
    }
}
