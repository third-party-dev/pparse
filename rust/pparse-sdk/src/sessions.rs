use alloc::collections::BTreeMap;
use pparse_msg::Input;

/// Live state of nodes, kept in the plugin context between steps (spec/step-contract.md, "Live state").
///
/// A plugin takes the state of `input.node` at the start of a step and puts it back when its output
/// is live. A state that is not put back is gone, which is what `done`, `failed` and a `save` step want.
pub struct Sessions<S>(BTreeMap<(u64, u64), S>);

impl<S> Default for Sessions<S> {
    fn default() -> Self {
        Sessions(BTreeMap::new())
    }
}

impl<S> Sessions<S> {
    pub fn take(&mut self, input: &Input) -> Option<S> {
        self.0.remove(&(input.node.id, input.node.generation))
    }

    pub fn put(&mut self, input: &Input, state: S) {
        self.put_at((input.node.id, input.node.generation), state);
    }

    /// The same at a later step, for the node (id and generation) of an earlier one: an output borrows from its state, which
    /// can only be put back when the output is gone.
    pub fn put_at(&mut self, node: (u64, u64), state: S) {
        self.0.insert(node, state);
    }
}
