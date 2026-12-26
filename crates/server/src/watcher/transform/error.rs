use snafu::Snafu;

#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    #[snafu(display("Failed to parse transform regular expression `{pattern}`, error: {source}"))]
    ParseRegex { pattern: String, source: regex::Error },
}
