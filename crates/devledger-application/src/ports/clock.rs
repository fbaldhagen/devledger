use devledger_domain::common::Timestamp;

/// Source of the current time. Injected so tests can control it.
pub trait Clock: Send + Sync {
    fn now(&self) -> Timestamp;
}
