//! Capstone binary entry point. All real work lives in the library
//! (`ex10_robot_monitor::run`); this just spins up the multi-thread tokio
//! runtime and hands off, so the async loop and Elm architecture stay testable
//! as library code.
#[tokio::main(flavor = "multi_thread")]
async fn main() -> anyhow::Result<()> {
    ex10_robot_monitor::run().await
}
