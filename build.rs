/// The skills are embedded in the program, so build it again when a skill is added or removed.
fn main() {
    println!("cargo:rerun-if-changed=plugin");
}
