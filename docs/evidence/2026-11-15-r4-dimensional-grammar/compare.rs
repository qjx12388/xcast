use std::io::{self, BufRead};
fn main() {
    for line in io::stdin().lock().lines() {
        let input = line.unwrap();
        let plain = xcast_core::calculator_entry(&input).map(|entry| entry.title);
        let explicit = xcast_core::calculator_entry(&format!("= {input}")).map(|entry| entry.title);
        println!("{:?}\t{:?}\t{:?}", input, plain, explicit);
    }
}
