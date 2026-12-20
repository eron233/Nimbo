//! Trusted embedded scripts only. This is not a sandbox or a browser JS runtime.
#![forbid(unsafe_code)]
use boa_engine::{Context, Source};
use nimbo_core::{dom::{self, Document}, raster::{self, Surface}, style::Sheet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabError { Script, WrongResult, Mutation, Document, Render }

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
}
