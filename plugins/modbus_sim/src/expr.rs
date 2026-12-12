//! 极简表达式：点位、常量、四则运算、比较与逻辑。
//!
//! 只做求值，不允许副作用；出错返回中文提示，直接显示在规则编辑器里。
//!
//! 语法（大小写不敏感的逻辑词）：
//! ```text
//! 液位 >= 950 and 水泵运行 == 0
//! (温度 - 25) * 1.8 + 32 > 80
//! not [泵状态 回显]
//! ```

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Num(f64),
    Var(String),
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Bin(Op, Box<Expr>, Box<Expr>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    And,
    Or,
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Sym(&'static str),
    LParen,
    RParen,
}

fn tokenize(text: &str) -> Result<Vec<Tok>, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '(' {
            out.push(Tok::LParen);
            i += 1;
            continue;
        }
        if c == ')' {
            out.push(Tok::RParen);
            i += 1;
            continue;
        }
        if c == '[' {
            // 带空格的点名
            let mut j = i + 1;
            let mut name = String::new();
            while j < chars.len() && chars[j] != ']' {
                name.push(chars[j]);
                j += 1;
            }
            if j >= chars.len() {
                return Err("方括号没有闭合".into());
            }
            out.push(Tok::Ident(name.trim().to_owned()));
            i = j + 1;
            continue;
        }
        if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit()))
        {
            let mut j = i;
            let mut text = String::new();
            while j < chars.len() && (chars[j].is_ascii_digit() || chars[j] == '.') {
                text.push(chars[j]);
                j += 1;
            }
            let value = text
                .parse::<f64>()
                .map_err(|_| format!("数字写错了：{text}"))?;
            out.push(Tok::Num(value));
            i = j;
            continue;
        }
        // 双字符运算符
        let two: String = chars[i..(i + 2).min(chars.len())].iter().collect();
        let sym = match two.as_str() {
            "<=" => Some("<="),
            ">=" => Some(">="),
            "==" => Some("=="),
            "!=" => Some("!="),
            "&&" => Some("&&"),
            "||" => Some("||"),
            _ => None,
        };
        if let Some(s) = sym {
            out.push(Tok::Sym(s));
            i += 2;
            continue;
        }
        let one = match c {
            '<' => Some("<"),
            '>' => Some(">"),
            '=' => Some("=="),
            '+' => Some("+"),
            '-' => Some("-"),
            '*' => Some("*"),
            '/' => Some("/"),
            '!' => Some("!"),
            _ => None,
        };
        if let Some(s) = one {
            out.push(Tok::Sym(s));
            i += 1;
            continue;
        }
        if c.is_alphanumeric() || c == '_' {
            let mut j = i;
            let mut text = String::new();
            while j < chars.len()
                && (chars[j].is_alphanumeric() || chars[j] == '_' || chars[j] == '.')
            {
                text.push(chars[j]);
                j += 1;
            }
            let lower = text.to_ascii_lowercase();
            match lower.as_str() {
                "and" => out.push(Tok::Sym("&&")),
                "or" => out.push(Tok::Sym("||")),
                "not" => out.push(Tok::Sym("!")),
                _ => out.push(Tok::Ident(text)),
            }
            i = j;
            continue;
        }
        return Err(format!("看不懂的字符：{c}"));
    }
    Ok(out)
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn eat_sym(&mut self, sym: &str) -> bool {
        if let Some(Tok::Sym(s)) = self.peek()
            && *s == sym
        {
            self.pos += 1;
            return true;
        }
        false
    }

    fn parse_or(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_and()?;
        while self.eat_sym("||") {
            let right = self.parse_and()?;
            left = Expr::Bin(Op::Or, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_cmp()?;
        while self.eat_sym("&&") {
            let right = self.parse_cmp()?;
            left = Expr::Bin(Op::And, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_cmp(&mut self) -> Result<Expr, String> {
        let left = self.parse_add()?;
        for (sym, op) in [
            ("<=", Op::Le),
            (">=", Op::Ge),
            ("==", Op::Eq),
            ("!=", Op::Ne),
            ("<", Op::Lt),
            (">", Op::Gt),
        ] {
            if self.eat_sym(sym) {
                let right = self.parse_add()?;
                return Ok(Expr::Bin(op, Box::new(left), Box::new(right)));
            }
        }
        Ok(left)
    }

    fn parse_add(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_mul()?;
        loop {
            if self.eat_sym("+") {
                let right = self.parse_mul()?;
                left = Expr::Bin(Op::Add, Box::new(left), Box::new(right));
            } else if self.eat_sym("-") {
                let right = self.parse_mul()?;
                left = Expr::Bin(Op::Sub, Box::new(left), Box::new(right));
            } else {
                return Ok(left);
            }
        }
    }

    fn parse_mul(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_unary()?;
        loop {
            if self.eat_sym("*") {
                let right = self.parse_unary()?;
                left = Expr::Bin(Op::Mul, Box::new(left), Box::new(right));
            } else if self.eat_sym("/") {
                let right = self.parse_unary()?;
                left = Expr::Bin(Op::Div, Box::new(left), Box::new(right));
            } else {
                return Ok(left);
            }
        }
    }

    fn parse_unary(&mut self) -> Result<Expr, String> {
        if self.eat_sym("-") {
            return Ok(Expr::Neg(Box::new(self.parse_unary()?)));
        }
        if self.eat_sym("!") {
            return Ok(Expr::Not(Box::new(self.parse_unary()?)));
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Result<Expr, String> {
        match self.peek().cloned() {
            Some(Tok::Num(v)) => {
                self.pos += 1;
                Ok(Expr::Num(v))
            }
            Some(Tok::Ident(name)) => {
                self.pos += 1;
                Ok(Expr::Var(name))
            }
            Some(Tok::LParen) => {
                self.pos += 1;
                let inner = self.parse_or()?;
                match self.peek() {
                    Some(Tok::RParen) => {
                        self.pos += 1;
                        Ok(inner)
                    }
                    _ => Err("括号没有闭合".into()),
                }
            }
            Some(tok) => Err(format!("这里不该出现 {tok:?}")),
            None => Err("表达式不完整".into()),
        }
    }
}

impl Expr {
    pub fn parse(text: &str) -> Result<Expr, String> {
        let toks = tokenize(text)?;
        if toks.is_empty() {
            return Err("表达式为空".into());
        }
        let mut parser = Parser { toks, pos: 0 };
        let expr = parser.parse_or()?;
        if parser.pos != parser.toks.len() {
            return Err("表达式结尾有多余内容".into());
        }
        Ok(expr)
    }

    /// 求值；`lookup` 负责把点名换成当前值。
    pub fn eval(&self, lookup: &dyn Fn(&str) -> Option<f64>) -> Result<f64, String> {
        Ok(match self {
            Expr::Num(v) => *v,
            Expr::Var(name) => lookup(name).ok_or_else(|| format!("没有这个点：{name}"))?,
            Expr::Neg(inner) => -inner.eval(lookup)?,
            Expr::Not(inner) => {
                if inner.eval(lookup)? == 0.0 {
                    1.0
                } else {
                    0.0
                }
            }
            Expr::Bin(op, a, b) => {
                // 逻辑运算短路
                match op {
                    Op::And => {
                        if a.eval(lookup)? == 0.0 {
                            return Ok(0.0);
                        }
                        return Ok(if b.eval(lookup)? != 0.0 { 1.0 } else { 0.0 });
                    }
                    Op::Or => {
                        if a.eval(lookup)? != 0.0 {
                            return Ok(1.0);
                        }
                        return Ok(if b.eval(lookup)? != 0.0 { 1.0 } else { 0.0 });
                    }
                    _ => {}
                }
                let (x, y) = (a.eval(lookup)?, b.eval(lookup)?);
                match op {
                    Op::Add => x + y,
                    Op::Sub => x - y,
                    Op::Mul => x * y,
                    Op::Div => {
                        if y == 0.0 {
                            return Err("除数为 0".into());
                        }
                        x / y
                    }
                    Op::Lt => bool_num(x < y),
                    Op::Le => bool_num(x <= y),
                    Op::Gt => bool_num(x > y),
                    Op::Ge => bool_num(x >= y),
                    Op::Eq => bool_num((x - y).abs() < 1e-9),
                    Op::Ne => bool_num((x - y).abs() >= 1e-9),
                    Op::And | Op::Or => unreachable!(),
                }
            }
        })
    }
}

fn bool_num(v: bool) -> f64 {
    if v { 1.0 } else { 0.0 }
}
