use snafu::Snafu;

#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum FinderError {
    #[snafu(display("Invalid finder: {finder}"))]
    InvalidFinder { finder: String },

    #[snafu(display("Could not build builtin finder options: {message}"))]
    BuildBuiltinFinderOptions { message: String },

    #[snafu(display("Could not spawn external program {program}, error: {source}"))]
    SpawnExternalProgram { program: String, source: std::io::Error },

    #[snafu(display("Could not join spawned task, error: {source}"))]
    JoinTask { source: tokio::task::JoinError },

    #[snafu(display("Could not open stdin"))]
    OpenStdin,

    #[snafu(display("Could not write stdin, error: {source}"))]
    WriteStdin { source: std::io::Error },

    #[snafu(display("Could not read stdout, error: {source}"))]
    ReadStdout { source: std::io::Error },
}
