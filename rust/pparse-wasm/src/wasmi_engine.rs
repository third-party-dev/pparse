//! wasmi, an interpreter.

use crate::{Bounds, Cause, Engine, Export, Instance, Kind, Module, Refused, Stopped};
use wasmi::errors::LimiterError;
use wasmi::{Config, Func, Linker, Memory, ResourceLimiter, Store, TrapCode, Val, ValType};

pub struct Wasmi(wasmi::Engine);

impl Wasmi {
    /// Exactly the profile: MVP plus mutable globals, sign extension, non-trapping float-to-int, bulk memory and multi-value. SIMD and
    /// memory64 are off by building wasmi without its `simd` and `memory64` features.
    pub fn new() -> Self {
        let mut config = Config::default();
        config
            .wasm_mutable_global(true)
            .wasm_sign_extension(true)
            .wasm_saturating_float_to_int(true)
            .wasm_multi_value(true)
            .wasm_bulk_memory(true)
            .wasm_reference_types(false)
            .wasm_multi_memory(false)
            .wasm_tail_call(false)
            .wasm_extended_const(false)
            .wasm_custom_page_sizes(false)
            .wasm_wide_arithmetic(false)
            .consume_fuel(true);
        Wasmi(wasmi::Engine::new(&config))
    }
}

fn first_line(e: &wasmi::Error) -> String {
    e.to_string().lines().next().unwrap_or("").into()
}

impl Engine for Wasmi {
    fn module(&self, bytes: &[u8]) -> Result<Box<dyn Module>, Refused> {
        let module = wasmi::Module::new(&self.0, bytes).map_err(|e| Refused::Invalid(first_line(&e)))?;
        if let Some(i) = module.imports().next() {
            let first = (i.module().to_string(), i.name().to_string());
            return Err(Refused::Imports { count: module.imports().count(), first });
        }
        Ok(Box::new(Checked(module)))
    }
}

struct Checked(wasmi::Module);

/// Refuses what is above the limits, and remembers that it did so for memory.
struct Limits {
    bounds: Bounds,
    refused: bool,
}

impl ResourceLimiter for Limits {
    fn memory_growing(&mut self, _: usize, desired: usize, _: Option<usize>) -> Result<bool, LimiterError> {
        self.refused |= desired > self.bounds.memory;
        Ok(desired <= self.bounds.memory)
    }
    fn table_growing(&mut self, _: usize, desired: usize, _: Option<usize>) -> Result<bool, LimiterError> {
        Ok(desired <= self.bounds.table)
    }
    fn instances(&self) -> usize {
        1
    }
    fn tables(&self) -> usize {
        1
    }
    fn memories(&self) -> usize {
        1
    }
}

struct Running {
    store: Store<Limits>,
    instance: wasmi::Instance,
    memory: Option<Memory>,
    functions: Vec<(Func, Kind)>,
}

fn stopped(e: &wasmi::Error, store: &Store<Limits>) -> Stopped {
    let cause = match e.as_trap_code() {
        Some(TrapCode::OutOfFuel) => Cause::Fuel,
        Some(TrapCode::StackOverflow) => Cause::Stack,
        _ if store.data().refused => Cause::Memory,
        _ => Cause::Trap,
    };
    Stopped { cause, text: first_line(e) }
}

fn refuel(store: &mut Store<Limits>) {
    let fuel = store.data().bounds.fuel;
    store.set_fuel(fuel).expect("the engine counts fuel");
}

impl Module for Checked {
    fn instance(&self, bounds: Bounds) -> Result<Box<dyn Instance>, Stopped> {
        let mut store = Store::new(self.0.engine(), Limits { bounds, refused: false });
        store.limiter(|l| l);
        refuel(&mut store);
        match Linker::new(self.0.engine()).instantiate_and_start(&mut store, &self.0) {
            Ok(instance) => {
                let memory = instance.get_memory(&store, "memory");
                Ok(Box::new(Running { store, instance, memory, functions: Vec::new() }))
            }
            Err(e) => Err(stopped(&e, &store)),
        }
    }
}

impl Instance for Running {
    fn export(&mut self, name: &str, arguments: usize, result: Kind) -> Option<Export> {
        let f = self.instance.get_func(&self.store, name)?;
        let results: &[ValType] = match result {
            Kind::Nothing => &[],
            Kind::I32 => &[ValType::I32],
            Kind::I64 => &[ValType::I64],
        };
        let t = f.ty(&self.store);
        if t.params().len() != arguments || t.params().iter().any(|p| *p != ValType::I32) || t.results() != results {
            return None;
        }
        self.functions.push((f, result));
        Some(Export(self.functions.len() - 1))
    }

    fn has_memory(&self) -> bool {
        self.memory.is_some()
    }

    fn refuel(&mut self) {
        refuel(&mut self.store);
    }

    fn call(&mut self, function: Export, arguments: &[i32]) -> Result<i64, Stopped> {
        let (f, result) = self.functions[function.0];
        let arguments: Vec<Val> = arguments.iter().map(|a| Val::I32(*a)).collect();
        let mut results = [Val::I64(0)];
        let room = if result == Kind::Nothing { 0 } else { 1 };
        f.call(&mut self.store, &arguments, &mut results[..room]).map_err(|e| stopped(&e, &self.store))?;
        Ok(match results[0] {
            Val::I32(n) => n.into(),
            Val::I64(n) => n,
            _ => 0,
        })
    }

    fn read(&self, at: usize, length: usize) -> Option<Vec<u8>> {
        self.memory?.data(&self.store).get(at..at.checked_add(length)?).map(<[u8]>::to_vec)
    }

    fn write(&mut self, at: usize, data: &[u8]) -> bool {
        self.memory.is_some_and(|m| m.write(&mut self.store, at, data).is_ok())
    }
}
