//! A bounded interpreter for one approved WebAssembly laboratory fixture.
use std::cell::RefCell;

use boa_engine::{Context, JsNativeError, JsResult, JsValue, NativeFunction, js_string};
use nimbo_core::dom::{self, Document};
use wasmi::{
    Config, EnforcedLimits, Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder,
    TrapCode, TypedFunc,
};

use crate::LabError;

const MODULE_LIMIT: usize = 16 * 1024;
const MEMORY_LIMIT: usize = 2 * 64 * 1024;
const FUEL_BUDGET: u64 = 10_000;

// (module (func (export "add") (param i32 i32) (result i32)
//   local.get 0 local.get 1 i32.add))
const ADD_FIXTURE: &[u8] = &[
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00,
    0x01, 0x07, 0x01, 0x60, 0x02, 0x7f, 0x7f, 0x01, 0x7f,
    0x03, 0x02, 0x01, 0x00,
    0x07, 0x07, 0x01, 0x03, b'a', b'd', b'd', 0x00, 0x00,
    0x0a, 0x09, 0x01, 0x07, 0x00, 0x20, 0x00, 0x20, 0x01, 0x6a, 0x0b,
];

#[derive(Debug, PartialEq, Eq)]
enum ModuleError {
    InputLimit,
    Validation,
    Imports,
    Instantiate,
    Export,
    Fuel,
    Trap,
}

struct FixtureInstance {
    store: Store<StoreLimits>,
    add: TypedFunc<(i32, i32), i32>,
}

impl FixtureInstance {
    fn instantiate(bytes: &[u8]) -> Result<Self, ModuleError> {
        if bytes.len() > MODULE_LIMIT {
            return Err(ModuleError::InputLimit);
        }
        let mut config = Config::default();
        config
            .consume_fuel(true)
            .allow_start_fn(false)
            .enforced_limits(EnforcedLimits::strict())
            .set_max_recursion_depth(64)
            .set_max_stack_height(64 * 1024)
            .wasm_multi_memory(false);
        let engine = Engine::new(&config);
        let module = Module::new(&engine, bytes).map_err(|_| ModuleError::Validation)?;
        if module.imports().next().is_some() {
            return Err(ModuleError::Imports);
        }
        let limits = StoreLimitsBuilder::new()
            .instances(1)
            .memories(1)
            .memory_size(MEMORY_LIMIT)
            .tables(1)
            .table_elements(128)
            .build();
        let mut store = Store::new(&engine, limits);
        store.limiter(|limits| limits);
        store.set_fuel(FUEL_BUDGET).map_err(|_| ModuleError::Fuel)?;
        let instance = Linker::new(&engine)
            .instantiate_and_start(&mut store, &module)
            .map_err(|_| ModuleError::Instantiate)?;
        let add = instance
            .get_typed_func::<(i32, i32), i32>(&store, "add")
            .map_err(|_| ModuleError::Export)?;
        Ok(Self { store, add })
    }

    fn call(&mut self, left: i32, right: i32) -> Result<i32, ModuleError> {
        self.add.call(&mut self.store, (left, right)).map_err(|error| {
            if error.as_trap_code() == Some(TrapCode::OutOfFuel) {
                ModuleError::Fuel
            } else {
                ModuleError::Trap
            }
        })
    }
}

fn bridge_error() -> boa_engine::JsError {
    JsNativeError::typ().with_message("Invalid WebAssembly fixture call").into()
}

fn read_i32(value: &JsValue) -> JsResult<i32> {
    let number = value.as_number().ok_or_else(bridge_error)?;
    if !((i32::MIN as f64)..=(i32::MAX as f64)).contains(&number) || number.fract() != 0.0 {
        return Err(bridge_error());
    }
    Ok(number as i32)
}

fn wasm_add(_: &JsValue, arguments: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let [left, right] = arguments else { return Err(bridge_error()) };
    let (left, right) = (read_i32(left)?, read_i32(right)?);
    let instance = context.get_data::<RefCell<FixtureInstance>>().ok_or_else(bridge_error)?;
    let mut instance = instance.try_borrow_mut().map_err(|_| bridge_error())?;
    instance.call(left, right).map(JsValue::from).map_err(|_| bridge_error())
}

fn register_fixture(context: &mut Context) -> Result<(), LabError> {
    let instance = FixtureInstance::instantiate(ADD_FIXTURE).map_err(|_| LabError::Script)?;
    context.insert_data(RefCell::new(instance));
    context.register_global_builtin_callable(js_string!("nimboWasmAdd"), 2, NativeFunction::from_fn_ptr(wasm_add))
        .map_err(|_| LabError::Script)
}

pub fn fixture_document() -> Result<Document, LabError> {
    let mut document = dom::parse("<main><p id='status'>Waiting</p></main>").map_err(|_| LabError::Document)?;
    crate::bridge::run_with(&mut document,
        "nimboSetText('status', String(nimboWasmAdd(19, 23)))",
        register_fixture,
    )?;
    Ok(document)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(wat: &str) -> Result<FixtureInstance, ModuleError> {
        FixtureInstance::instantiate(&wat::parse_str(wat).unwrap())
    }

    #[test]
    fn reaches_dom_through_javascript_and_wraps_i32_arithmetic() {
        assert_eq!(fixture_document().unwrap().simple_text("status"), Ok("42"));
        let mut instance = FixtureInstance::instantiate(ADD_FIXTURE).unwrap();
        assert_eq!(instance.call(i32::MAX, 1), Ok(i32::MIN));
    }

    #[test]
    fn refuses_invalid_input_imports_and_start_functions() {
        assert!(matches!(FixtureInstance::instantiate(&[0; MODULE_LIMIT + 1]), Err(ModuleError::InputLimit)));
        assert!(matches!(FixtureInstance::instantiate(b"invalid"), Err(ModuleError::Validation)));
        assert!(matches!(module(r#"(module (import "host" "open" (func)))"#), Err(ModuleError::Imports)));
        assert!(matches!(module("(module (func $start) (start $start))"), Err(ModuleError::Validation)));
        assert!(matches!(module(r#"(module (func (export "add")))"#), Err(ModuleError::Export)));
    }

    #[test]
    fn bounds_linear_memory_at_instantiation_and_growth() {
        assert!(matches!(module("(module (memory 3))"), Err(ModuleError::Instantiate)));
        let mut instance = module(r#"(module (memory 1)
            (func (export "add") (param i32 i32) (result i32)
                i32.const 1
                memory.grow))"#).unwrap();
        assert_eq!(instance.call(0, 0), Ok(1));
        assert_eq!(instance.call(0, 0), Ok(-1));
    }

    #[test]
    fn stops_execution_when_the_instance_runs_out_of_fuel() {
        let mut instance = module(r#"(module
            (func (export "add") (param i32 i32) (result i32)
                (loop br 0)
                i32.const 0))"#).unwrap();
        assert_eq!(instance.call(0, 0), Err(ModuleError::Fuel));
    }

    #[test]
    fn javascript_rejects_non_i32_arguments() {
        let mut document = dom::parse("<p id='status'>Waiting</p>").unwrap();
        for source in ["nimboWasmAdd('1', 1)", "nimboWasmAdd(1, 1.5)", "nimboWasmAdd(2147483648, 1)"] {
            assert_eq!(crate::bridge::run_with(&mut document, source, register_fixture), Err(LabError::Script));
        }
        assert_eq!(document.simple_text("status"), Ok("Waiting"));
    }
}
