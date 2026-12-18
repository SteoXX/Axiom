fn main() -> std::process::ExitCode {
    axiom_background::engine_entry().unwrap_or(std::process::ExitCode::FAILURE)
}
