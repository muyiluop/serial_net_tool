//! 点位模型：区域、数据类型、字节序、编解码与值生成器。

/// 四个 Modbus 数据区。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Area {
    Holding,
    Input,
    Coil,
    Discrete,
}

impl Area {
    pub fn code(self) -> &'static str {
        match self {
            Area::Holding => "holding",
            Area::Input => "input",
            Area::Coil => "coil",
            Area::Discrete => "discrete",
        }
    }

    pub fn from_code(text: &str) -> Area {
        match text {
            "input" => Area::Input,
            "coil" => Area::Coil,
            "discrete" => Area::Discrete,
            _ => Area::Holding,
        }
    }

    pub fn zh(self) -> &'static str {
        match self {
            Area::Holding => "保持寄存器",
            Area::Input => "输入寄存器",
            Area::Coil => "线圈",
            Area::Discrete => "离散输入",
        }
    }

    /// 线圈/离散输入按位编址，其余按寄存器编址。
    pub fn is_bits(self) -> bool {
        matches!(self, Area::Coil | Area::Discrete)
    }

    pub fn writable(self) -> bool {
        matches!(self, Area::Holding | Area::Coil)
    }
}

/// 数据类型。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DType {
    Bool,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}

impl DType {
    pub fn code(self) -> &'static str {
        match self {
            DType::Bool => "bool",
            DType::I16 => "i16",
            DType::U16 => "u16",
            DType::I32 => "i32",
            DType::U32 => "u32",
            DType::F32 => "f32",
            DType::F64 => "f64",
        }
    }

    pub fn from_code(text: &str) -> DType {
        match text {
            "bool" => DType::Bool,
            "i16" => DType::I16,
            "i32" => DType::I32,
            "u32" => DType::U32,
            "f32" => DType::F32,
            "f64" => DType::F64,
            _ => DType::U16,
        }
    }

    /// 界面里显示的名字（顺便标出占几个寄存器）。
    pub fn zh(self) -> &'static str {
        match self {
            DType::Bool => "Bool 位",
            DType::I16 => "Int16",
            DType::U16 => "UInt16",
            DType::I32 => "Int32 (2 寄存器)",
            DType::U32 => "UInt32 (2 寄存器)",
            DType::F32 => "Float32 (2 寄存器)",
            DType::F64 => "Float64 (4 寄存器)",
        }
    }

    /// 占用的寄存器数（Bool 在寄存器区也占 1 个）。
    pub fn regs(self) -> usize {
        match self {
            DType::Bool | DType::I16 | DType::U16 => 1,
            DType::I32 | DType::U32 | DType::F32 => 2,
            DType::F64 => 4,
        }
    }
}

/// 字节序 / 字序（只对 1–2 个寄存器的类型有意义）。
#[allow(clippy::upper_case_acronyms)] // ABCD/CDAB/BADC/DCBA 是 Modbus 里的通用写法
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WordOrder {
    /// 单个寄存器，高字节在前
    AB,
    /// 单个寄存器，低字节在前
    BA,
    /// 两个寄存器，字序正常
    ABCD,
    /// 两个字交换
    CDAB,
    /// 每个字内字节交换
    BADC,
    /// 字序与字节序都交换
    DCBA,
}

impl WordOrder {
    pub fn code(self) -> &'static str {
        match self {
            WordOrder::AB => "AB",
            WordOrder::BA => "BA",
            WordOrder::ABCD => "ABCD",
            WordOrder::CDAB => "CDAB",
            WordOrder::BADC => "BADC",
            WordOrder::DCBA => "DCBA",
        }
    }

    pub fn from_code(text: &str) -> WordOrder {
        match text {
            "BA" => WordOrder::BA,
            "CDAB" => WordOrder::CDAB,
            "BADC" => WordOrder::BADC,
            "DCBA" => WordOrder::DCBA,
            "ABCD" => WordOrder::ABCD,
            _ => WordOrder::AB,
        }
    }

    /// 该类型可选的字节序。
    pub fn options(dtype: DType) -> Vec<WordOrder> {
        match dtype.regs() {
            1 => vec![WordOrder::AB, WordOrder::BA],
            2 => vec![
                WordOrder::ABCD,
                WordOrder::CDAB,
                WordOrder::BADC,
                WordOrder::DCBA,
            ],
            _ => vec![WordOrder::ABCD],
        }
    }

    /// 交换排列（自身就是逆运算）。
    pub fn apply(self, words: &mut [u16]) {
        match self {
            WordOrder::AB | WordOrder::ABCD => {}
            WordOrder::BA => {
                if let Some(w) = words.first_mut() {
                    *w = w.swap_bytes();
                }
            }
            WordOrder::CDAB => {
                if words.len() >= 2 {
                    words.swap(0, 1);
                }
            }
            WordOrder::BADC => {
                for w in words.iter_mut() {
                    *w = w.swap_bytes();
                }
            }
            WordOrder::DCBA => {
                if words.len() >= 2 {
                    words.swap(0, 1);
                }
                for w in words.iter_mut() {
                    *w = w.swap_bytes();
                }
            }
        }
    }
}

/// 值生成器：每 tick 推进一次。
#[derive(Clone, Debug, PartialEq)]
pub enum Gen {
    /// 固定值（手动）
    Static,
    /// 积分：value += rate * dt，适合液位、温度缓变
    Integrate { rate: f64, min: f64, max: f64 },
    /// 斜坡：每隔 interval_ms 走 step
    Ramp {
        step: f64,
        interval_ms: u32,
        min: f64,
        max: f64,
        acc: u32,
    },
    /// 正弦波动
    Sine {
        amp: f64,
        period_ms: u32,
        offset: f64,
        t: u32,
    },
    /// 区间随机
    Random {
        min: f64,
        max: f64,
        interval_ms: u32,
        acc: u32,
        seed: u32,
    },
    /// 计数
    Counter { step: f64, min: f64, max: f64 },
    /// 跟随另一个点：value = src * gain + bias
    Follow { src: u32, gain: f64, bias: f64 },
}

impl Gen {
    pub fn kind(&self) -> &'static str {
        match self {
            Gen::Static => "static",
            Gen::Integrate { .. } => "integrate",
            Gen::Ramp { .. } => "ramp",
            Gen::Sine { .. } => "sine",
            Gen::Random { .. } => "random",
            Gen::Counter { .. } => "counter",
            Gen::Follow { .. } => "follow",
        }
    }

    pub fn zh(&self) -> &'static str {
        match self {
            Gen::Static => "固定",
            Gen::Integrate { .. } => "积分",
            Gen::Ramp { .. } => "斜坡",
            Gen::Sine { .. } => "正弦",
            Gen::Random { .. } => "随机",
            Gen::Counter { .. } => "计数",
            Gen::Follow { .. } => "跟随",
        }
    }

    /// 卡片上的一句话说明。
    pub fn summary(&self) -> String {
        match self {
            Gen::Static => "固定值".into(),
            Gen::Integrate { rate, min, max } => {
                format!("{rate:+.3}/s · {min}..{max}")
            }
            Gen::Ramp {
                step,
                interval_ms,
                min,
                max,
                ..
            } => format!("每 {interval_ms}ms {step:+} · {min}..{max}"),
            Gen::Sine { amp, period_ms, .. } => format!("幅值 {amp} · 周期 {period_ms}ms"),
            Gen::Random {
                min,
                max,
                interval_ms,
                ..
            } => format!("{min}..{max} · 每 {interval_ms}ms"),
            Gen::Counter { step, min, max } => format!("{step:+}/拍 · {min}..{max}"),
            Gen::Follow { gain, bias, .. } => format!("源点 ×{gain} {bias:+}"),
        }
    }

    /// 参数文本（编辑器里显示 / 解析）。
    pub fn params(&self) -> String {
        match self {
            Gen::Static => String::new(),
            Gen::Integrate { rate, min, max } => format!("{rate} {min} {max}"),
            Gen::Ramp {
                step,
                interval_ms,
                min,
                max,
                ..
            } => format!("{step} {interval_ms} {min} {max}"),
            Gen::Sine {
                amp,
                period_ms,
                offset,
                ..
            } => format!("{amp} {period_ms} {offset}"),
            Gen::Random {
                min,
                max,
                interval_ms,
                ..
            } => format!("{min} {max} {interval_ms}"),
            Gen::Counter { step, min, max } => format!("{step} {min} {max}"),
            Gen::Follow { gain, bias, .. } => format!("{gain} {bias}"),
        }
    }

    /// 参数提示。
    pub fn params_hint(kind: &str) -> &'static str {
        match kind {
            "integrate" => "速率/秒 下限 上限，例：20 0 1000",
            "ramp" => "步长 间隔ms 下限 上限，例：2 100 0 1000",
            "sine" => "幅值 周期ms 偏移，例：50 5000 500",
            "random" => "下限 上限 间隔ms，例：0 1000 500",
            "counter" => "步长 下限 上限，例：1 0 65535",
            "follow" => "增益 偏移，源点用「跟随点」选择",
            "static" => "值固定不变，改值请回点位「编辑」里改当前值",
            _ => "",
        }
    }

    /// 从编辑器文本构造生成器。
    pub fn parse(kind: &str, params: &str, src: u32) -> Result<Gen, String> {
        let nums: Vec<f64> = params
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|s| !s.is_empty())
            .map(|s| s.parse::<f64>().map_err(|_| format!("参数不是数字：{s}")))
            .collect::<Result<_, _>>()?;
        let num = |i: usize, default: f64| nums.get(i).copied().unwrap_or(default);
        Ok(match kind {
            "static" => Gen::Static,
            "integrate" => Gen::Integrate {
                rate: num(0, 1.0),
                min: num(1, 0.0),
                max: num(2, 65535.0),
            },
            "ramp" => Gen::Ramp {
                step: num(0, 1.0),
                interval_ms: num(1, 100.0).max(10.0) as u32,
                min: num(2, 0.0),
                max: num(3, 65535.0),
                acc: 0,
            },
            "sine" => Gen::Sine {
                amp: num(0, 10.0),
                period_ms: num(1, 5000.0).max(50.0) as u32,
                offset: num(2, 0.0),
                t: 0,
            },
            "random" => Gen::Random {
                min: num(0, 0.0),
                max: num(1, 65535.0),
                interval_ms: num(2, 500.0).max(10.0) as u32,
                acc: 0,
                seed: 0x1234_5678,
            },
            "counter" => Gen::Counter {
                step: num(0, 1.0),
                min: num(1, 0.0),
                max: num(2, 65535.0),
            },
            "follow" => Gen::Follow {
                src,
                gain: num(0, 1.0),
                bias: num(1, 0.0),
            },
            other => return Err(format!("未知生成器：{other}")),
        })
    }

    /// 推进一次，返回值是否变化。
    pub fn step(&mut self, value: &mut f64, dt_ms: u32, src_value: Option<f64>) -> bool {
        let before = *value;
        match self {
            Gen::Static => {}
            Gen::Integrate { rate, min, max } => {
                *value = (*value + *rate * dt_ms as f64 / 1000.0).clamp(*min, *max);
            }
            Gen::Ramp {
                step,
                interval_ms,
                min,
                max,
                acc,
            } => {
                *acc += dt_ms;
                while *acc >= *interval_ms {
                    *acc -= *interval_ms;
                    *value += *step;
                    if *value > *max || *value < *min {
                        *value = if *step >= 0.0 { *min } else { *max };
                    }
                }
            }
            Gen::Sine {
                amp,
                period_ms,
                offset,
                t,
            } => {
                *t = (*t + dt_ms) % *period_ms;
                let phase = *t as f64 / *period_ms as f64 * std::f64::consts::TAU;
                *value = *offset + *amp * phase.sin();
            }
            Gen::Random {
                min,
                max,
                interval_ms,
                acc,
                seed,
            } => {
                *acc += dt_ms;
                if *acc >= *interval_ms {
                    *acc = 0;
                    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let r = (*seed >> 8) as f64 / 16_777_216.0;
                    *value = *min + (*max - *min) * r;
                }
            }
            Gen::Counter { step, min, max } => {
                *value += *step;
                if *value > *max {
                    *value = *min;
                } else if *value < *min {
                    *value = *max;
                }
            }
            Gen::Follow { gain, bias, .. } => {
                if let Some(src) = src_value {
                    *value = src * *gain + *bias;
                }
            }
        }
        (*value - before).abs() > f64::EPSILON
    }
}

/// 一个模拟点位。
#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    pub id: u32,
    pub name: String,
    pub area: Area,
    pub addr: u16,
    pub dtype: DType,
    pub order: WordOrder,
    /// 工程值 = 原始值 * scale + offset
    pub scale: f64,
    pub offset: f64,
    pub writable: bool,
    pub value: f64,
    pub generator: Gen,
}

impl Point {
    pub fn new(id: u32, name: impl Into<String>, area: Area, addr: u16, dtype: DType) -> Self {
        let order = if dtype.regs() > 1 {
            WordOrder::ABCD
        } else {
            WordOrder::AB
        };
        Self {
            id,
            name: name.into(),
            area,
            addr,
            dtype,
            order,
            scale: 1.0,
            offset: 0.0,
            writable: area.writable(),
            value: 0.0,
            generator: Gen::Static,
        }
    }

    /// 占用的地址数（位区按位，寄存器区按寄存器）。
    pub fn span(&self) -> u16 {
        if self.area.is_bits() && self.dtype == DType::Bool {
            1
        } else {
            self.dtype.regs() as u16
        }
    }

    pub fn end(&self) -> u32 {
        self.addr as u32 + self.span() as u32 - 1
    }

    pub fn is_bit(&self) -> bool {
        self.area.is_bits()
    }

    pub fn bit(&self) -> bool {
        self.value != 0.0
    }

    pub fn eng(&self) -> f64 {
        self.value * self.scale + self.offset
    }

    /// 当前值的显示文本。
    pub fn display(&self) -> String {
        if self.dtype == DType::Bool || self.is_bit() {
            return if self.bit() {
                "ON".into()
            } else {
                "OFF".into()
            };
        }
        if self.scale != 1.0 || self.offset != 0.0 {
            let eng = self.eng();
            return format!("{} ({})", trim_num(eng), trim_num(self.value));
        }
        trim_num(self.value)
    }

    /// 值编码成寄存器（按字节序排列）。
    pub fn encode(&self) -> Vec<u16> {
        let mut words: Vec<u16> = match self.dtype {
            DType::Bool => vec![u16::from(self.bit())],
            DType::I16 => vec![(self.value as i16) as u16],
            DType::U16 => vec![self.value as u16],
            DType::I32 => words_from(&(self.value as i32).to_be_bytes()),
            DType::U32 => words_from(&(self.value as u32).to_be_bytes()),
            DType::F32 => words_from(&(self.value as f32).to_be_bytes()),
            DType::F64 => words_from(&self.value.to_be_bytes()),
        };
        self.order.apply(&mut words);
        words
    }

    /// 从寄存器（线上顺序）解码出值。
    pub fn decode(&mut self, words: &[u16]) {
        let mut w = words.to_vec();
        self.order.apply(&mut w);
        self.value = match self.dtype {
            DType::Bool => f64::from(w.first().copied().unwrap_or(0) & 1),
            DType::I16 => w.first().copied().unwrap_or(0) as i16 as f64,
            DType::U16 => f64::from(w.first().copied().unwrap_or(0)),
            DType::I32 => {
                let b = bytes_from(&w);
                f64::from(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
            }
            DType::U32 => {
                let b = bytes_from(&w);
                f64::from(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
            }
            DType::F32 => {
                let b = bytes_from(&w);
                f64::from(f32::from_be_bytes([b[0], b[1], b[2], b[3]]))
            }
            DType::F64 => {
                let b = bytes_from(&w);
                f64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
            }
        };
    }
}

fn words_from(bytes: &[u8]) -> Vec<u16> {
    bytes
        .chunks(2)
        .map(|c| u16::from_be_bytes([c[0], c[1]]))
        .collect()
}

fn bytes_from(words: &[u16]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_be_bytes()).collect()
}

/// 去掉多余的小数零。
pub fn trim_num(value: f64) -> String {
    if !value.is_finite() {
        return value.to_string();
    }
    if (value - value.round()).abs() < 1e-9 {
        return format!("{}", value.round() as i64);
    }
    let text = format!("{value:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}
