/// How a backend can run one operation.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Capability {
    /// Inside a transaction, rolled back with the rest of the step.
    Transactional,
    /// Only outside a transaction: one journaled statement at a time (D9).
    OutsideTransaction,
    /// Not on this backend at all, for the given reason.
    Unsupported(&'static str),
    /// Raw SQL restricted to other backends: nothing to run here.
    Skip,
}
