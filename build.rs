fn main() -> Result<(), Box<dyn std::error::Error>> {
    tonic_build::configure()
        .build_transport(false)
        .compile_protos(&["proto/worker.proto"], &["proto"])?;
    Ok(())
}
