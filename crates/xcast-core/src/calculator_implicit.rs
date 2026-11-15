//! Normalize a conservative, measured subset of implicit multiplication.
//! Unsupported tokens return `None` so the caller can use its existing routes.

#[derive(Clone, Debug, PartialEq)]
enum Token<'a> { Number(&'a str), Constant(&'a str), Function(&'a str), Op(char), Left, Right, Comma }

fn tokens(input: &str) -> Option<Vec<Token<'_>>> {
    if input.len() > 512 { return None; }
    let mut result = Vec::new();
    let mut i = 0;
    while i < input.len() {
        let c = input[i..].chars().next()?;
        if c.is_whitespace() { i += c.len_utf8(); continue; }
        if c.is_ascii_digit() || c == '.' {
            let start = i;
            let bytes = input.as_bytes();
            if c == '0' && matches!(bytes.get(i + 1), Some(b'x' | b'X' | b'b' | b'B' | b'o' | b'O')) {
                let radix = match bytes[i + 1].to_ascii_lowercase() { b'x' => 16, b'b' => 2, _ => 8 };
                i += 2;
                let digits = i;
                while i < bytes.len() && (bytes[i] as char).to_digit(radix).is_some() { i += 1; }
                if i == digits { return None; }
            } else {
                let mut dot = false;
                let mut digit = false;
                while i < input.len() {
                    let b = bytes[i];
                    if b.is_ascii_digit() { digit = true; i += 1; }
                    else if b == b'.' && !dot { dot = true; i += 1; }
                    else { break; }
                }
                if !digit { return None; }
                if matches!(bytes.get(i), Some(b'e' | b'E')) {
                    i += 1;
                    if matches!(bytes.get(i), Some(b'+' | b'-')) { i += 1; }
                    let exponent = i;
                    while bytes.get(i).is_some_and(u8::is_ascii_digit) { i += 1; }
                    if i == exponent { return None; }
                }
            }
            // These measured unit literals remain intact for the quantity evaluator.
            let mut unit_start = i;
            while input.as_bytes().get(unit_start).is_some_and(u8::is_ascii_whitespace) { unit_start += 1; }
            let mut unit_end = unit_start;
            while input.as_bytes().get(unit_end).is_some_and(u8::is_ascii_alphabetic) { unit_end += 1; }
            if matches!(&input[unit_start..unit_end], "m" | "km" | "ft") { i = unit_end; }
            result.push(Token::Number(&input[start..i]));
        } else if c.is_ascii_alphabetic() || c == 'π' {
            let start = i;
            i += c.len_utf8();
            if c != 'π' {
                while i < input.len() && (input.as_bytes()[i].is_ascii_alphanumeric() || input.as_bytes()[i] == b'_') { i += 1; }
            }
            let word = &input[start..i];
            if word == "log2" && matches!(result.last(), Some(Token::Number(_))) {
                result.push(Token::Function("log"));
                result.push(Token::Number(&input[i-1..i]));
                if result.len() > 256 { return None; }
                continue;
            }
            result.push(match word {
                "pi" | "π" | "tau" | "phi" => Token::Constant(word),
                "sin" | "cos" | "sqrt" | "sum" => Token::Function(word),
                _ => return None,
            });
        } else {
            let spaced_percent = c == '%' && i > 0 && input.as_bytes()[i - 1].is_ascii_whitespace()
                && input[i + 1..].trim_start().starts_with('(');
            i += c.len_utf8();
            result.push(match c {
                '%' if spaced_percent => Token::Op('r'), '+' | '-' | '*' | '/' | '%' | '^' | '!' => Token::Op(c), '(' => Token::Left, ')' => Token::Right, ',' => Token::Comma, _ => return None });
        }
        if result.len() > 256 { return None; }
    }
    Some(result)
}

#[derive(Clone, Copy)]
enum Operator { Binary(char), Unary(char) }
fn precedence(op: Operator) -> u8 {
    match op { Operator::Binary('+' | '-') => 10, Operator::Binary('*' | '/' | '%' | 'r') => 20, Operator::Unary(_) => 25, Operator::Binary('^') => 30, _ => 0 }
}
fn reduce(values: &mut Vec<String>, operators: &mut Vec<Operator>) -> Option<()> {
    let op = operators.pop()?;
    let right = values.pop()?;
    let text = match op {
        Operator::Unary('+') => right,
        Operator::Unary(op) => format!("({op}{right})"),
        Operator::Binary(op) => { let left = values.pop()?; let op = if op == 'r' { '%' } else { op }; format!("({left}{op}{right})") },
    };
    if text.len() > 512 { return None; }
    values.push(text);
    Some(())
}

struct Parser<'a> { tokens: Vec<Token<'a>>, pos: usize, adjacency: bool, radix_percent: bool }
impl Parser<'_> {
    fn expression(&mut self, depth: usize) -> Option<String> {
        if depth > 32 { return None; }
        let mut values = Vec::new();
        let mut operators = Vec::new();
        let mut expect_operand = true;
        let mut scientific = false;
        loop {
            let Some(token) = self.tokens.get(self.pos).cloned() else { break };
            if matches!(token, Token::Right | Token::Comma) { break; }
            if let Token::Op(op) = token {
                if op == '!' {
                    if expect_operand { return None; }
                    let value = values.pop()?;
                    values.push(format!("xcastfactorial({value})"));
                    self.pos += 1;
                    scientific = false;
                    continue;
                }
                // A percent followed by a number is remainder; otherwise it is
                // postfix percentage, including before an opening parenthesis.
                if op == '%' && !expect_operand
                    && !matches!(self.tokens.get(self.pos + 1), Some(Token::Number(_))) {
                    let value = values.pop()?;
                    // The native engine rejects postfix percentage on a value
                    // that still has radix formatting, but accepts it after a
                    // conversion to decimal (for example multiplication by pi).
                    if crate::calculator_bases::calculate(&value).is_some_and(|v|
                        v.starts_with("0x") || v.starts_with("0b") || v.starts_with("0o")) {
                        self.radix_percent = true;
                    }
                    values.push(format!("({value}%)"));
                    self.pos += 1;
                    scientific = false;
                    continue;
                }
                self.pos += 1;
                if expect_operand {
                    if !matches!(op, '+' | '-') { return None; }
                    operators.push(Operator::Unary(op));
                } else {
                    let incoming = Operator::Binary(op);
                    while operators.last().is_some_and(|&top| precedence(top) > precedence(incoming) || (precedence(top) == precedence(incoming) && op != '^')) {
                        reduce(&mut values, &mut operators)?;
                    }
                    operators.push(incoming);
                    expect_operand = true;
                }
                continue;
            }
            let adjacent = !expect_operand;
            if adjacent {
                if scientific || matches!(token, Token::Number(_) | Token::Function("sum")) { return None; }
                // Adjacency folds the preceding multiplicative/power segment, but not additive operators.
                while operators.last().is_some_and(|&op| precedence(op) > 10) { reduce(&mut values, &mut operators)?; }
            }
            self.pos += 1;
            scientific = matches!(&token, Token::Number(n) if !n.starts_with("0x") && !n.starts_with("0X") && (n.contains('e') || n.contains('E')));
            let value = match token {
                Token::Number(n) | Token::Constant(n) => n.to_owned(),
                Token::Left => {
                    let value = self.expression(depth + 1)?;
                    if self.tokens.get(self.pos) != Some(&Token::Right) { return None; }
                    self.pos += 1;
                    format!("({value})")
                }
                Token::Function("log") => {
                    let Some(Token::Number(value)) = self.tokens.get(self.pos) else { return None; };
                    self.pos += 1;
                    format!("log({value})")
                }
                Token::Function(name) => {
                    if self.tokens.get(self.pos) != Some(&Token::Left) { return None; }
                    self.pos += 1;
                    let mut args = vec![self.expression(depth + 1)?];
                    while self.tokens.get(self.pos) == Some(&Token::Comma) {
                        self.pos += 1;
                        args.push(self.expression(depth + 1)?);
                        if args.len() > 64 { return None; }
                    }
                    if self.tokens.get(self.pos) != Some(&Token::Right) { return None; }
                    self.pos += 1;
                    if (name != "sum" && args.len() != 1) || (name == "sum" && args.is_empty()) { return None; }
                    format!("{name}({})", args.join(","))
                }
                _ => return None,
            };
            values.push(value);
            if adjacent {
                self.adjacency = true;
                operators.push(Operator::Binary('*'));
                reduce(&mut values, &mut operators)?;
            }
            expect_operand = false;
        }
        if expect_operand { return None; }
        while !operators.is_empty() { reduce(&mut values, &mut operators)?; }
        if values.len() != 1 { return None; }
        values.pop()
    }
}

/// Returns normalized syntax and whether adjacency was consumed, only after a complete parse.
fn parse(input: &str) -> Option<(String, bool, bool)> {
    let mut parser = Parser { tokens: tokens(input)?, pos: 0, adjacency: false, radix_percent: false };
    let result = parser.expression(0)?;
    if parser.pos != parser.tokens.len() || result.len() > 512 { return None; }
    Some((result, parser.adjacency, parser.radix_percent))
}

pub(crate) fn normalize(input: &str) -> Option<(String, bool)> {
    let (result, adjacency, _) = parse(input)?;
    Some((result, adjacency))
}

/// A measured invalid postfix percentage applied to a radix-valued operand.
pub(crate) fn rejects_radix_percent(input: &str) -> bool {
    parse(input).is_some_and(|(_, _, rejected)| rejected)
}

#[cfg(test)]
mod tests {
    use super::normalize;
    #[test]
    fn folds_adjacent_terms_at_the_observed_boundaries() {
        for (input, expected) in [
            ("-2pi^2", "(((-2)*pi)^2)"),
            ("2/3pi^2", "(((2/3)*pi)^2)"), ("2^3^2pi", "((2^(3^2))*pi)"),
            ("2pi^2^3", "((2*pi)^(2^3))"), ("2pi/3^2", "((2*pi)/(3^2))"),
            ("+2pi^2", "((2*pi)^2)"), ("2m pi", "(2m*pi)"),
            ("50%pi", "((50%)*pi)"), ("5%(3)pi", "(((5%)*(3))*pi)"),
            ("2%3pi^2", "(((2%3)*pi)^2)"), ("2pi%-3", "(((2*pi)%)-3)"),
            ("2*pi%/2+3pi", "(((2*(pi%))/2)+(3*pi))"),
            ("2log2(8)", "((2*log(2))*(8))"),
            ("5%(-2)pi", "(((5%)*((-2)))*pi)"),
            ("5 %(-2)pi", "((5%((-2)))*pi)"),
            ("2pi!", "xcastfactorial((2*pi))"), ("2^3!pi", "((2^xcastfactorial(3))*pi)"),
            ("2+3pi^2", "(2+((3*pi)^2))"), ("2(3+4)^2", "((2*((3+4)))^2)"),
            ("(2)(3)^2", "(((2)*(3))^2)"), ("2sin(1)^2", "((2*sin(1))^2)"),
            ("sum(2pi,3)", "sum((2*pi),3)"),
        ] { assert_eq!(normalize(input), Some((expected.into(), true)), "{input}"); }
        assert_eq!(normalize("-2*pi^2"), Some(("((-2)*(pi^2))".into(), false)));
        assert_eq!(normalize("2e+1"), Some(("2e+1".into(), false)));
        assert_eq!(normalize("0x2pi"), Some(("(0x2*pi)".into(), true)));
        assert_eq!(normalize("(2e2)pi"), Some(("((2e2)*pi)".into(), true)));
        assert_eq!(normalize("2+3"), Some(("(2+3)".into(), false)));
        assert_eq!(normalize("5 % (-2)"), Some(("(5%((-2)))".into(), false)));
        assert_eq!(normalize("-5 % (-2)"), Some(("((-5)%((-2)))".into(), false)));
    }
    #[test]
    fn detects_postfix_percentage_on_radix_results() {
        for input in ["0x5%(2)", "0x5%pi", "(0x5+1)%(2)", "0x5%(2)pi"] {
            assert!(super::rejects_radix_percent(input), "{input}");
        }
        for input in ["0x5%2pi", "0x2pi%", "(0x5*0.5)%(2)", "(0x5/2)%(2)", "0x5 %(-2)"] {
            assert!(!super::rejects_radix_percent(input), "{input}");
        }
    }
    #[test]
    fn leaves_ambiguous_or_unsupported_syntax_to_other_routes() {
        for input in ["2 3", "2e", "2e3pi", "2sum(1,2)", "2abs(-3)", "log2(8)",  "2\"3\"", "2(3)junk", "pi2", "2(3", "2+", "sin(1,2)"] {
            assert_eq!(normalize(input), None, "{input}");
        }
        assert!(normalize(&"1".repeat(513)).is_none());
        assert!(normalize(&format!("{}1{}", "(".repeat(33), ")".repeat(33))).is_none());
    }
}
