/// Outcome of a managed task.
///
/// A task returning [`ExitStatus::FatalError`] triggers a global shutdown.
#[derive(Debug)]
pub enum ExitStatus<E = std::convert::Infallible> {
    /// The task completed successfully.
    Success,
    /// The task failed, but other tasks may continue.
    Error(E),
    /// The task failed and the whole lifecycle should shut down.
    FatalError(E),
}
