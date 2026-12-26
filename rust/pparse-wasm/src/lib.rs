//! What pparse and yannt need from a WASM engine: to call exports with whole numbers, and to copy bytes. What the exports are called
//! and mean is up to the caller, and which engine it is can be seen only here.
//!
//! Every engine is set to exactly the pparse profile (spec/wasm-profile.md). Modules are hostile: one that imports anything is refused,
//! and fuel, memory and the depth of calls have limits.
#![forbid(unsafe_code)]

#[cfg(feature = "wasmi")]
mod wasmi_engine;

/// An engine that is set to the profile.
pub trait Engine: Send + Sync {
    /// Check a module. Nothing of it runs.
    fn module(&self, bytes: &[u8]) -> Result<Box<dyn Module>, Refused>;
}

/// A module of the profile that imports nothing.
pub trait Module: Send + Sync {
    /// A new instance with full fuel. The start function of the module runs, so this can stop as a call can.
    fn instance(&self, bounds: Bounds) -> Result<Box<dyn Instance>, Stopped>;
}

pub trait Instance: Send {
    /// A function that takes this many `i32` and gives this, and nothing else.
    fn export(&mut self, name: &str, arguments: usize, result: Kind) -> Option<Export>;
    /// Whether the module exports its memory, as `memory`. Without it, nothing can be read or written.
    fn has_memory(&self) -> bool;
    /// Fill up the fuel. Calls share what there is: a step of a plugin is two calls.
    fn refuel(&mut self);
    /// 0 if the function gives nothing. An `i32` keeps its sign. After an error, what the instance holds may be inconsistent.
    fn call(&mut self, function: Export, arguments: &[i32]) -> Result<i64, Stopped>;
    /// A copy, or `None` if it is not all inside of the memory. Nothing is allocated then.
    fn read(&self, at: usize, length: usize) -> Option<Vec<u8>>;
    /// False, and nothing is written, if it is not all inside of the memory.
    fn write(&mut self, at: usize, data: &[u8]) -> bool;
}

/// A function of the instance that it was asked of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Export(usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Nothing,
    I32,
    I64,
}

/// What an instance may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    /// About an instruction each. The number is not the same in two engines.
    pub fuel: u64,
    /// Bytes of memory.
    pub memory: usize,
    /// Entries of its table.
    pub table: usize,
}

/// Why a module was not taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not WASM of the profile; the first line of what the engine says.
    Invalid(String),
    /// How many imports it has, and the module and name of the first.
    Imports { count: usize, first: (String, String) },
}

/// Why a call did not come back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stopped {
    pub cause: Cause,
    /// The first line of what the engine says.
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    Fuel,
    Stack,
    /// Anything else, after the instance was refused memory.
    Memory,
    Trap,
}

/// The engine of this build.
#[cfg(feature = "wasmi")]
pub fn engine() -> Box<dyn Engine> {
    Box::new(wasmi_engine::Wasmi::new())
}
