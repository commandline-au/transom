//! Calculator (R15): standard and scientific, as Windows' Calculator.
//!
//! `transom-calculator`. Standard works as Windows' does, each operator
//! applied as it comes (2 + 3 × 4 = 20); Scientific follows precedence and
//! brackets (2 + 3 × 4 = 14). The keyboard works as on Windows: digits,
//! + - * / ^ %, Enter or =, Backspace, Delete (CE), Escape (C), ( and ).

use crate::{CalcKey, CalcRow, CalculatorWindow};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Mod,
}

impl Op {
    fn sign(self) -> &'static str {
        match self {
            Op::Add => "+",
            Op::Sub => "−",
            Op::Mul => "×",
            Op::Div => "÷",
            Op::Pow => "^",
            Op::Mod => "mod",
        }
    }

    fn rank(self) -> u8 {
        match self {
            Op::Add | Op::Sub => 1,
            Op::Mul | Op::Div | Op::Mod => 2,
            Op::Pow => 3,
        }
    }

    fn apply(self, a: f64, b: f64) -> Result<f64, &'static str> {
        let r = match self {
            Op::Add => a + b,
            Op::Sub => a - b,
            Op::Mul => a * b,
            Op::Div if b == 0.0 => return Err(if a == 0.0 { "Result is undefined" } else { "Cannot divide by zero" }),
            Op::Div => a / b,
            Op::Mod if b == 0.0 => return Err("Cannot divide by zero"),
            Op::Mod => a % b,
            Op::Pow => a.powf(b),
        };
        checked(r)
    }
}

fn checked(r: f64) -> Result<f64, &'static str> {
    if r.is_nan() {
        Err("Invalid input")
    } else if r.is_infinite() {
        Err("Overflow")
    } else {
        Ok(r)
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64, String),
    Op(Op),
    Open,
    Close,
}

/// The calculator's state; `press` takes one key at a time.
#[derive(Default)]
pub struct Calc {
    pub scientific: bool,
    /// Angles in degrees (Windows' DEG), else radians.
    pub radians: bool,
    /// The number being typed (digits and a point), if one is.
    entry: String,
    /// The value shown when nothing is being typed (a result).
    value: f64,
    /// How `value` is written in the expression line (sqr(5)), if it came
    /// from a function.
    label: Option<String>,
    /// The expression so far.
    toks: Vec<Tok>,
    /// The last operation, for = pressed again (2 + 3 = = gives 8).
    repeat: Option<(Op, f64)>,
    /// What the expression line shows after =.
    done: Option<String>,
    error: Option<&'static str>,
    pub memory: Option<f64>,
}

impl Calc {
    pub fn new() -> Calc {
        Calc::default()
    }

    /// The big number.
    pub fn display(&self) -> String {
        if let Some(e) = self.error {
            return e.to_string();
        }
        if !self.entry.is_empty() {
            return group(&self.entry);
        }
        format_number(self.value)
    }

    /// The line above it: the expression so far.
    pub fn expression(&self) -> String {
        if let Some(d) = &self.done {
            return d.clone();
        }
        let mut parts: Vec<String> = self.toks.iter().map(tok_text).collect();
        if let Some(l) = &self.label {
            parts.push(l.clone());
        }
        parts.join(" ")
    }

    fn current(&self) -> f64 {
        if self.entry.is_empty() { self.value } else { self.entry.parse().unwrap_or(0.0) }
    }

    /// The number typed or shown, as the expression gets it.
    fn operand(&mut self) -> Tok {
        let v = self.current();
        let text = self.label.take().unwrap_or_else(|| format_number(v));
        self.entry.clear();
        self.value = v;
        Tok::Num(v, text)
    }

    fn fail(&mut self, e: &'static str) {
        self.error = Some(e);
        self.entry.clear();
        self.toks.clear();
        self.label = None;
        self.repeat = None;
    }

    fn clear(&mut self) {
        let (s, r, m) = (self.scientific, self.radians, self.memory);
        *self = Calc { scientific: s, radians: r, memory: m, ..Calc::default() };
    }

    /// A number is expected next (an operator or bracket was the last thing).
    fn wants_number(&self) -> bool {
        matches!(self.toks.last(), None | Some(Tok::Op(_)) | Some(Tok::Open))
    }

    pub fn press(&mut self, key: &str) {
        if self.error.is_some() {
            // After an error only a fresh start makes sense (as Windows).
            self.clear();
            if matches!(key, "C" | "CE" | "back") {
                return;
            }
        }
        match key {
            "C" => self.clear(),
            "CE" => {
                self.entry.clear();
                self.value = 0.0;
                self.label = None;
                if self.done.is_some() {
                    self.clear();
                }
            }
            "back" => {
                if self.done.is_some() {
                    self.done = None;
                } else {
                    self.entry.pop();
                    if self.entry == "-" {
                        self.entry.clear();
                    }
                }
            }
            "." => {
                self.start_typing();
                if !self.entry.contains('.') {
                    if self.entry.is_empty() || self.entry == "-" {
                        self.entry.push('0');
                    }
                    self.entry.push('.');
                }
            }
            d if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => {
                self.start_typing();
                let digits = self.entry.chars().filter(|c| c.is_ascii_digit()).count();
                if digits >= 16 {
                    return;
                }
                if self.entry == "0" {
                    self.entry.clear();
                } else if self.entry == "-0" {
                    self.entry = "-".into();
                }
                self.entry.push_str(d);
            }
            "+" | "-" | "*" | "/" | "^" | "mod" => {
                let op = match key {
                    "+" => Op::Add,
                    "-" => Op::Sub,
                    "*" => Op::Mul,
                    "/" => Op::Div,
                    "^" => Op::Pow,
                    _ => Op::Mod,
                };
                self.operator(op);
            }
            "=" => self.equals(),
            "(" if self.scientific => {
                if self.done.is_some() {
                    self.restart();
                }
                if !self.wants_number() {
                    // 2 ( 3 ) is 2 × (3), as Windows reads it.
                    if self.entry.is_empty() && self.label.is_none() && matches!(self.toks.last(), Some(Tok::Close)) {
                        self.toks.push(Tok::Op(Op::Mul));
                    } else {
                        return;
                    }
                }
                self.entry.clear();
                self.label = None;
                self.toks.push(Tok::Open);
            }
            ")" if self.scientific => {
                let open = self.toks.iter().filter(|t| **t == Tok::Open).count();
                let close = self.toks.iter().filter(|t| **t == Tok::Close).count();
                if open > close {
                    if !matches!(self.toks.last(), Some(Tok::Close)) || !self.entry.is_empty() || self.label.is_some() {
                        let t = self.operand();
                        self.toks.push(t);
                    }
                    self.toks.push(Tok::Close);
                    match eval_tail(&self.toks) {
                        Ok(v) => self.value = v,
                        Err(e) => self.fail(e),
                    }
                }
            }
            "MC" => self.memory = None,
            "MR" => {
                if let Some(m) = self.memory {
                    self.start_typing();
                    self.entry.clear();
                    self.value = m;
                    self.label = None;
                }
            }
            "MS" => self.memory = Some(self.current()),
            "M+" => self.memory = Some(self.memory.unwrap_or(0.0) + self.current()),
            "M-" => self.memory = Some(self.memory.unwrap_or(0.0) - self.current()),
            "deg" => self.radians = !self.radians,
            "pi" | "e" => {
                self.start_typing();
                self.entry.clear();
                self.value = if key == "pi" { std::f64::consts::PI } else { std::f64::consts::E };
                self.label = Some(if key == "pi" { "π".into() } else { "e".into() });
            }
            "%" => self.percent(),
            f => self.function(f),
        }
    }

    /// Typing a digit after = starts afresh; after an operator, a new number.
    fn start_typing(&mut self) {
        if self.done.is_some() {
            self.restart();
        }
        if self.label.is_some() {
            self.label = None;
            self.entry.clear();
        }
    }

    /// After =, the next number starts a new calculation.
    fn restart(&mut self) {
        self.done = None;
        self.toks.clear();
        self.entry.clear();
        self.label = None;
        self.value = 0.0;
    }

    fn operator(&mut self, op: Op) {
        if self.done.is_some() {
            // 2 + 3 = then × 4 carries on from 5.
            self.done = None;
            self.toks.clear();
            self.label = Some(format_number(self.value));
        }
        if self.wants_number() && self.entry.is_empty() && self.label.is_none() {
            // Another operator straight after one replaces it.
            if let Some(Tok::Op(_)) = self.toks.last() {
                self.toks.pop();
                self.toks.push(Tok::Op(op));
                return;
            }
        }
        if !matches!(self.toks.last(), Some(Tok::Close)) || !self.entry.is_empty() || self.label.is_some() {
            let t = self.operand();
            self.toks.push(t);
        }
        // Standard: what is there so far is worked out at once. Scientific:
        // the part that precedence allows (2 + 3 × shows 3, 2 × 3 + shows 6).
        let shown = if self.scientific { eval_ready(&self.toks, op) } else { eval(&self.toks, false) };
        match shown {
            Ok(Some(v)) => self.value = v,
            Ok(None) => {}
            Err(e) => return self.fail(e),
        }
        self.toks.push(Tok::Op(op));
    }

    fn equals(&mut self) {
        if self.done.is_some() {
            // = again repeats the last operation on the result.
            if let Some((op, b)) = self.repeat {
                let a = self.value;
                match op.apply(a, b) {
                    Ok(v) => {
                        self.done = Some(format!("{} {} {} =", format_number(a), op.sign(), format_number(b)));
                        self.value = v;
                    }
                    Err(e) => self.fail(e),
                }
            }
            return;
        }
        if !matches!(self.toks.last(), Some(Tok::Close)) || !self.entry.is_empty() || self.label.is_some() {
            let t = self.operand();
            self.toks.push(t);
        }
        // Brackets left open are closed.
        let open = self.toks.iter().filter(|t| **t == Tok::Open).count();
        let close = self.toks.iter().filter(|t| **t == Tok::Close).count();
        for _ in close..open {
            self.toks.push(Tok::Close);
        }
        self.repeat = match self.toks.as_slice() {
            [.., Tok::Op(op), Tok::Num(b, _)] => Some((*op, *b)),
            _ => None,
        };
        let line = format!("{} =", self.toks.iter().map(tok_text).collect::<Vec<_>>().join(" "));
        match eval(&self.toks, self.scientific) {
            Ok(v) => {
                self.value = v.unwrap_or(self.value);
                self.toks.clear();
                self.done = Some(line);
            }
            Err(e) => self.fail(e),
        }
    }

    /// Windows' %: after + or −, that percentage of the number before;
    /// otherwise the number over 100.
    fn percent(&mut self) {
        let x = self.current();
        let base = match self.toks.as_slice() {
            [.., Tok::Num(a, _), Tok::Op(Op::Add | Op::Sub)] if !self.scientific => Some(*a),
            [.., Tok::Op(Op::Add | Op::Sub)] if !self.scientific => eval(&self.toks[..self.toks.len() - 1], false).ok().flatten(),
            _ => None,
        };
        let v = match base {
            Some(a) => a * x / 100.0,
            None => x / 100.0,
        };
        self.entry.clear();
        self.value = v;
        self.label = Some(format_number(v));
        if self.done.is_some() {
            self.done = None;
            self.toks.clear();
        }
    }

    /// Functions of the number shown (1/x, x², √x, sin ...).
    fn function(&mut self, f: &str) {
        let x = self.current();
        let inner = self.label.clone().unwrap_or_else(|| format_number(x));
        let angle = |v: f64| if self.radians { v } else { v.to_radians() };
        let from_angle = |v: f64| if self.radians { v } else { v.to_degrees() };
        let r: Result<f64, &'static str> = match f {
            "neg" => {
                // While typing, ± changes the sign of what is typed.
                if !self.entry.is_empty() {
                    if let Some(rest) = self.entry.strip_prefix('-') {
                        self.entry = rest.to_string();
                    } else {
                        self.entry.insert(0, '-');
                    }
                    return;
                }
                Ok(-x)
            }
            "inv" if x == 0.0 => Err("Cannot divide by zero"),
            "inv" => Ok(1.0 / x),
            "sq" => checked(x * x),
            "cube" => checked(x * x * x),
            "cbrt" => Ok(x.cbrt()),
            "sqrt" if x < 0.0 => Err("Invalid input"),
            "sqrt" => Ok(x.sqrt()),
            "sin" => Ok(trig_tidy(angle(x).sin())),
            "cos" => Ok(trig_tidy(angle(x).cos())),
            "tan" => {
                let a = angle(x);
                if !self.radians && (x / 90.0).fract() == 0.0 && (x / 90.0) as i64 % 2 != 0 { Err("Invalid input") } else { checked(trig_tidy(a.tan())) }
            }
            "asin" | "acos" if !(-1.0..=1.0).contains(&x) => Err("Invalid input"),
            "asin" => Ok(from_angle(x.asin())),
            "acos" => Ok(from_angle(x.acos())),
            "atan" => Ok(from_angle(x.atan())),
            "ln" | "log" if x <= 0.0 => Err("Invalid input"),
            "ln" => Ok(x.ln()),
            "log" => Ok(x.log10()),
            "exp" => checked(x.exp()),
            "pow10" => checked(10f64.powf(x)),
            "abs" => Ok(x.abs()),
            "fact" => factorial(x),
            _ => return,
        };
        let label = match f {
            "neg" => format!("negate({inner})"),
            "inv" => format!("1/({inner})"),
            "sq" => format!("sqr({inner})"),
            "cube" => format!("cube({inner})"),
            "cbrt" => format!("cuberoot({inner})"),
            "sqrt" => format!("√({inner})"),
            "exp" => format!("e^({inner})"),
            "pow10" => format!("10^({inner})"),
            "abs" => format!("abs({inner})"),
            "fact" => format!("fact({inner})"),
            "asin" | "acos" | "atan" => format!("{}⁻¹({inner})", &f[1..]),
            other => format!("{other}({inner})"),
        };
        match r {
            Ok(v) => {
                if self.done.is_some() {
                    self.done = None;
                    self.toks.clear();
                }
                self.entry.clear();
                self.value = v;
                self.label = Some(label);
            }
            Err(e) => self.fail(e),
        }
    }
}

/// sin(180°) is 0, not 1.2e-16.
fn trig_tidy(v: f64) -> f64 {
    if v.abs() < 1e-15 { 0.0 } else { v }
}

fn factorial(x: f64) -> Result<f64, &'static str> {
    if x < 0.0 || x.fract() != 0.0 {
        return Err("Invalid input");
    }
    if x > 170.0 {
        return Err("Overflow");
    }
    Ok((1..=x as u64).fold(1.0, |a, n| a * n as f64))
}

fn tok_text(t: &Tok) -> String {
    match t {
        Tok::Num(_, s) => s.clone(),
        Tok::Op(o) => o.sign().to_string(),
        Tok::Open => "(".into(),
        Tok::Close => ")".into(),
    }
}

/// Works out an expression: with precedence (scientific) or left to right.
/// None when there is no number in it.
fn eval(toks: &[Tok], precedence: bool) -> Result<Option<f64>, &'static str> {
    if !precedence {
        let mut acc: Option<f64> = None;
        let mut pending: Option<Op> = None;
        for t in toks {
            match t {
                Tok::Num(v, _) => {
                    acc = Some(match (acc, pending.take()) {
                        (Some(a), Some(op)) => op.apply(a, *v)?,
                        _ => *v,
                    })
                }
                Tok::Op(o) => pending = Some(*o),
                _ => {}
            }
        }
        return Ok(acc);
    }
    // Shunting-yard into values and operators.
    let mut vals: Vec<f64> = Vec::new();
    let mut ops: Vec<Option<Op>> = Vec::new(); // None marks an open bracket
    fn reduce(vals: &mut Vec<f64>, op: Op) -> Result<(), &'static str> {
        let (Some(b), Some(a)) = (vals.pop(), vals.pop()) else { return Ok(()) };
        vals.push(op.apply(a, b)?);
        Ok(())
    }
    for t in toks {
        match t {
            Tok::Num(v, _) => vals.push(*v),
            Tok::Open => ops.push(None),
            Tok::Close => {
                while let Some(Some(op)) = ops.last().copied() {
                    ops.pop();
                    reduce(&mut vals, op)?;
                }
                ops.pop();
            }
            Tok::Op(o) => {
                while let Some(Some(top)) = ops.last().copied() {
                    // ^ is right-associative.
                    if top.rank() > o.rank() || (top.rank() == o.rank() && *o != Op::Pow) {
                        ops.pop();
                        reduce(&mut vals, top)?;
                    } else {
                        break;
                    }
                }
                ops.push(Some(*o));
            }
        }
    }
    while let Some(op) = ops.pop() {
        if let Some(op) = op {
            reduce(&mut vals, op)?;
        }
    }
    Ok(vals.last().copied())
}

/// What a scientific calculator can show when `next` is pressed: the value
/// of the trailing part that binds at least as tightly as `next`.
fn eval_ready(toks: &[Tok], next: Op) -> Result<Option<f64>, &'static str> {
    // From the end, back to the first operator looser than `next` (at this
    // bracket depth) or an open bracket.
    let mut depth = 0;
    let mut start = 0;
    for (i, t) in toks.iter().enumerate().rev() {
        match t {
            Tok::Close => depth += 1,
            Tok::Open if depth == 0 => {
                start = i + 1;
                break;
            }
            Tok::Open => depth -= 1,
            Tok::Op(o) if depth == 0 && o.rank() < next.rank() => {
                start = i + 1;
                break;
            }
            _ => {}
        }
    }
    eval(&toks[start..], true)
}

/// The value of the innermost bracket just closed.
fn eval_tail(toks: &[Tok]) -> Result<f64, &'static str> {
    let mut depth = 0;
    for (i, t) in toks.iter().enumerate().rev() {
        match t {
            Tok::Close => depth += 1,
            Tok::Open => {
                depth -= 1;
                if depth == 0 {
                    return eval(&toks[i..], true).map(|v| v.unwrap_or(0.0));
                }
            }
            _ => {}
        }
    }
    Ok(0.0)
}

/// A number as Windows' Calculator shows it: up to 16 significant digits,
/// thousands grouped, scientific notation when very large or small.
pub fn format_number(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    // Rounded to 16 significant digits first: f64 carries about 15.9, so
    // 0.1 + 0.2 shows 0.3.
    let sci = format!("{:.15e}", v);
    let (m, e) = sci.split_once('e').unwrap_or((&sci, "0"));
    let e: i32 = e.parse().unwrap_or(0);
    if !(-15..16).contains(&e) {
        let m = if m.contains('.') { m.trim_end_matches('0').trim_end_matches('.') } else { m };
        return format!("{m}e{}{}", if e < 0 { "-" } else { "+" }, e.abs());
    }
    let r: f64 = sci.parse().unwrap_or(v);
    let mut s = format!("{:.*}", (15 - e).clamp(0, 30) as usize, r);
    if s.contains('.') {
        s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    if s == "-0" {
        s = "0".into();
    }
    group(&s)
}

/// 1234567.5 as 1,234,567.5 (or as the region writes it, outside tests).
fn group(s: &str) -> String {
    #[cfg(not(test))]
    if !s.contains('e') {
        return crate::time::region().number(s);
    }
    group_plain(s)
}

fn group_plain(s: &str) -> String {
    let (sign, rest) = s.strip_prefix('-').map(|r| ("-", r)).unwrap_or(("", s));
    let (int, frac) = rest.split_once('.').map(|(i, f)| (i, Some(f))).unwrap_or((rest, None));
    let mut out = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    match frac {
        Some(f) => format!("{sign}{out}.{f}"),
        None => format!("{sign}{out}"),
    }
}

// ---- The window ----------------------------------------------------------

fn key(label: &str, k: &str, kind: i32) -> CalcKey {
    CalcKey { label: label.into(), key: k.into(), kind }
}

/// The buttons, row by row; kind 0 a function, 1 a digit, 2 =.
fn rows(scientific: bool, radians: bool) -> Vec<CalcRow> {
    let mut r: Vec<Vec<CalcKey>> = Vec::new();
    if scientific {
        r.push(vec![key(if radians { "RAD" } else { "DEG" }, "deg", 0), key("sin", "sin", 0), key("cos", "cos", 0), key("tan", "tan", 0), key("%", "%", 0)]);
        r.push(vec![key("sin⁻¹", "asin", 0), key("cos⁻¹", "acos", 0), key("tan⁻¹", "atan", 0), key("x³", "cube", 0), key("∛x", "cbrt", 0)]);
        r.push(vec![key("π", "pi", 0), key("e", "e", 0), key("CE", "CE", 0), key("C", "C", 0), key("⌫", "back", 0)]);
        r.push(vec![key("x²", "sq", 0), key("1/x", "inv", 0), key("|x|", "abs", 0), key("eˣ", "exp", 0), key("mod", "mod", 0)]);
        r.push(vec![key("√x", "sqrt", 0), key("(", "(", 0), key(")", ")", 0), key("n!", "fact", 0), key("÷", "/", 0)]);
        r.push(vec![key("xʸ", "^", 0), key("7", "7", 1), key("8", "8", 1), key("9", "9", 1), key("×", "*", 0)]);
        r.push(vec![key("10ˣ", "pow10", 0), key("4", "4", 1), key("5", "5", 1), key("6", "6", 1), key("−", "-", 0)]);
        r.push(vec![key("log", "log", 0), key("1", "1", 1), key("2", "2", 1), key("3", "3", 1), key("+", "+", 0)]);
        r.push(vec![key("ln", "ln", 0), key("+/−", "neg", 1), key("0", "0", 1), key(".", ".", 1), key("=", "=", 2)]);
    } else {
        r.push(vec![key("%", "%", 0), key("CE", "CE", 0), key("C", "C", 0), key("⌫", "back", 0)]);
        r.push(vec![key("1/x", "inv", 0), key("x²", "sq", 0), key("√x", "sqrt", 0), key("÷", "/", 0)]);
        r.push(vec![key("7", "7", 1), key("8", "8", 1), key("9", "9", 1), key("×", "*", 0)]);
        r.push(vec![key("4", "4", 1), key("5", "5", 1), key("6", "6", 1), key("−", "-", 0)]);
        r.push(vec![key("1", "1", 1), key("2", "2", 1), key("3", "3", 1), key("+", "+", 0)]);
        r.push(vec![key("+/−", "neg", 1), key("0", "0", 1), key(".", ".", 1), key("=", "=", 2)]);
    }
    r.into_iter().map(|keys| CalcRow { keys: ModelRc::new(VecModel::from(keys)) }).collect()
}

fn show(w: &CalculatorWindow, c: &Calc) {
    // For the VM test (tests/vm/calculator.ini): what is shown, as it changes.
    if std::env::var_os("TRANSOM_CALC_ECHO").is_some() {
        println!("calculator: [{}] {}", c.expression(), c.display());
    }
    w.set_display(c.display().into());
    w.set_expression(c.expression().into());
    w.set_has_memory(c.memory.is_some());
    w.set_scientific(c.scientific);
    w.set_rows(ModelRc::new(VecModel::from(rows(c.scientific, c.radians))));
}

/// A key typed on the keyboard, as a button's key (None: not ours).
fn typed(text: &str, ctrl: bool) -> Option<&'static str> {
    if ctrl {
        return None;
    }
    Some(match text {
        "0" => "0",
        "1" => "1",
        "2" => "2",
        "3" => "3",
        "4" => "4",
        "5" => "5",
        "6" => "6",
        "7" => "7",
        "8" => "8",
        "9" => "9",
        "." | "," => ".",
        "+" => "+",
        "-" => "-",
        "*" | "x" | "X" => "*",
        "/" => "/",
        "^" => "^",
        "%" => "%",
        "(" => "(",
        ")" => ")",
        "=" | "\n" | "\r" => "=",
        "\u{8}" => "back",
        "\u{7f}" => "CE",
        "\u{1b}" => "C",
        _ => return None,
    })
}

pub fn run(_args: Vec<String>) -> Result<(), String> {
    let w = CalculatorWindow::new().map_err(|e| e.to_string())?;
    let calc = Rc::new(RefCell::new(Calc::new()));
    // The mode last used is kept (desktop.ini's [calculator]).
    calc.borrow_mut().scientific = transom_ui::desktop().calculator_scientific;
    show(&w, &calc.borrow());
    w.on_pressed({
        let (ww, calc) = (w.as_weak(), calc.clone());
        move |k| {
            let w = ww.unwrap();
            calc.borrow_mut().press(&k);
            show(&w, &calc.borrow());
        }
    });
    w.on_typed({
        let (ww, calc) = (w.as_weak(), calc.clone());
        move |text, ctrl| {
            let w = ww.unwrap();
            if ctrl && (text == "c" || text == "C") {
                let r = crate::time::region();
                let v = calc.borrow().display().replace(r.group, "").replace(r.decimal, ".");
                transom_ui::set_clipboard(&v);
                return true;
            }
            if ctrl && (text == "v" || text == "V") {
                if let Some(t) = transom_ui::clipboard() {
                    let mut c = calc.borrow_mut();
                    for ch in t.trim().chars().filter(|c| !c.is_whitespace() && *c != ',') {
                        if let Some(k) = typed(&ch.to_string(), false) {
                            c.press(k);
                        }
                    }
                    drop(c);
                    show(&w, &calc.borrow());
                }
                return true;
            }
            match typed(&text, ctrl) {
                Some(k) => {
                    calc.borrow_mut().press(k);
                    show(&w, &calc.borrow());
                    true
                }
                None => false,
            }
        }
    });
    w.on_set_mode({
        let (ww, calc) = (w.as_weak(), calc.clone());
        move |scientific| {
            let w = ww.unwrap();
            calc.borrow_mut().scientific = scientific;
            let _ = transom_ui::set_desktop("calculator", if scientific { "scientific" } else { "standard" });
            show(&w, &calc.borrow());
        }
    });
    w.run().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(c: &mut Calc, ks: &str) -> String {
        for k in ks.split_whitespace() {
            c.press(k);
        }
        c.display()
    }

    #[test]
    fn standard_goes_left_to_right() {
        assert_eq!(keys(&mut Calc::new(), "2 + 3 * 4 ="), "20");
    }

    #[test]
    fn scientific_follows_precedence_and_brackets() {
        let mut c = Calc::new();
        c.scientific = true;
        assert_eq!(keys(&mut c, "2 + 3 * 4 ="), "14");
        let mut c = Calc::new();
        c.scientific = true;
        assert_eq!(keys(&mut c, "( 2 + 3 ) * 4 ="), "20");
        let mut c = Calc::new();
        c.scientific = true;
        assert_eq!(keys(&mut c, "2 ^ 3 ^ 2 ="), "512");
        // A bracket left open is closed at =.
        let mut c = Calc::new();
        c.scientific = true;
        assert_eq!(keys(&mut c, "2 * ( 3 + 4 ="), "14");
    }

    #[test]
    fn scientific_shows_what_precedence_allows() {
        let mut c = Calc::new();
        c.scientific = true;
        assert_eq!(keys(&mut c, "2 * 3 +"), "6");
        let mut c = Calc::new();
        c.scientific = true;
        assert_eq!(keys(&mut c, "2 + 3 *"), "3");
    }

    #[test]
    fn equals_again_repeats() {
        assert_eq!(keys(&mut Calc::new(), "2 + 3 = = ="), "11");
    }

    #[test]
    fn carries_on_from_a_result() {
        assert_eq!(keys(&mut Calc::new(), "2 + 3 = * 4 ="), "20");
        // A digit after = starts afresh.
        assert_eq!(keys(&mut Calc::new(), "2 + 3 = 7 + 1 ="), "8");
    }

    #[test]
    fn decimals_read_as_people_expect() {
        assert_eq!(keys(&mut Calc::new(), "0 . 1 + 0 . 2 ="), "0.3");
        assert_eq!(keys(&mut Calc::new(), "1 / 3 ="), "0.3333333333333333");
        // Windows (exact decimals) shows 0.6666666666666667; a double is just under 2/3.
        assert_eq!(keys(&mut Calc::new(), "2 / 3 ="), "0.6666666666666666");
        assert_eq!(keys(&mut Calc::new(), "1 0 / 4 ="), "2.5");
    }

    #[test]
    fn errors_are_named_and_cleared() {
        let mut c = Calc::new();
        assert_eq!(keys(&mut c, "5 / 0 ="), "Cannot divide by zero");
        assert_eq!(keys(&mut c, "7"), "7");
        assert_eq!(keys(&mut Calc::new(), "9 neg sqrt"), "Invalid input");
    }

    #[test]
    fn percent_as_windows() {
        assert_eq!(keys(&mut Calc::new(), "2 0 0 + 1 0 % ="), "220");
        assert_eq!(keys(&mut Calc::new(), "5 0 * 1 0 % ="), "5");
    }

    #[test]
    fn functions_and_their_labels() {
        let mut c = Calc::new();
        assert_eq!(keys(&mut c, "9 sqrt"), "3");
        assert_eq!(c.expression(), "√(9)");
        assert_eq!(keys(&mut c, "+ 1 ="), "4");
        assert_eq!(c.expression(), "√(9) + 1 =");
        let mut c = Calc::new();
        c.scientific = true;
        assert_eq!(keys(&mut c, "1 8 0 sin"), "0");
        assert_eq!(keys(&mut c, "C 9 0 sin"), "1");
        assert_eq!(keys(&mut c, "C 5 fact"), "120");
        assert_eq!(keys(&mut c, "C 1 0 0 0 log"), "3");
        c.press("deg");
        assert!(c.radians);
        assert_eq!(keys(&mut c, "C pi cos"), "-1");
    }

    #[test]
    fn typing_and_editing() {
        let mut c = Calc::new();
        assert_eq!(keys(&mut c, "1 2 3 4 5 6 7"), "1,234,567");
        assert_eq!(keys(&mut c, "back back"), "12,345");
        assert_eq!(keys(&mut c, "neg"), "-12,345");
        assert_eq!(keys(&mut c, ". 5"), "-12,345.5");
        assert_eq!(keys(&mut c, "CE"), "0");
        // Operators in a row: the last one counts.
        assert_eq!(keys(&mut Calc::new(), "6 + * 2 ="), "12");
    }

    #[test]
    fn memory() {
        let mut c = Calc::new();
        keys(&mut c, "5 MS C 2 M+ C MR");
        assert_eq!(c.display(), "7");
        assert_eq!(keys(&mut c, "MC"), "7");
        assert_eq!(c.memory, None);
    }

    #[test]
    fn big_and_small_numbers() {
        assert_eq!(format_number(1e20), "1e+20");
        assert_eq!(format_number(-2.5e-20), "-2.5e-20");
        assert_eq!(format_number(1234.5), "1,234.5");
        assert_eq!(format_number(12345678901234567890.0), "1.234567890123457e+19");
        assert_eq!(format_number(1e15), "1,000,000,000,000,000");
    }
}
