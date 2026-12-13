#[tokio::main]
async fn main() -> anyhow::Result<()> {
    obsync::cli::run().await
}
