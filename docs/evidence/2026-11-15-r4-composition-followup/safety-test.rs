#[cfg(test)]
#[test]
fn review_panic_bounds_temp() {
 let chars = ['1','2','0','m','f','t','s',' ','+','-','*','/','^','(',')','²','³','💥','\u{301}'];
 let mut state = 839127u64;
 for i in 0..10000 {
  let mut input = String::new();
  let limit = if i < 1000 { 500 } else { 100 };
  while input.len() < limit {
   state ^= state << 13; state ^= state >> 7; state ^= state << 17;
   let c = chars[state as usize % chars.len()];
   if input.len() + c.len_utf8() > limit { break; }
   input.push(c);
  }
  let _ = crate::search::calculator_entry(&input);
 }
 for n in [31,32,33,127,255,512] {
  for input in [format!("{}1 m / 1 m{} + 1", "(".repeat(n), ")".repeat(n)), format!("1 m / 1 m{}", "+1".repeat(n)),format!("2 ft ^ {}2", "-".repeat(n))] { let _ = crate::search::calculator_entry(&input); }
 }
}
