//! Prints what the engine reads of this machine (memory, graphics adapter),
//! its fingerprint and the local language model that suits it. Read-only.
//!
//! ```sh
//! cargo run -p cs-engine --example hardware_probe
//! ```

use cs_engine::hardware::{Hardware, recommended_llm};

fn main() {
    let hw = Hardware::probe();
    println!("{hw:#?}");
    println!("fingerprint: {}", hw.fingerprint());
    println!("local model suited: {}", recommended_llm(&hw).id);
}
