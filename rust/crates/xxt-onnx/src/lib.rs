//! A small ONNX reader and interpreter for exactly the operators ddddocr's `common_old.onnx` uses
//! (a dynamically quantized CNN, a com.microsoft DynamicQuantizeLSTM and a quantized MatMul). It
//! replaced tract (1.3.6): tract was most of the task process's size and of the phone library, and
//! the model needs only these 17 operators. Its own crate so that it keeps opt-level 3 while the
//! rest of the release build is optimized for size (rust/Cargo.toml).
//!
//! Each operator computes what ONNX Runtime computes, in the graph's order: the integer products are
//! exact, the float steps are the same IEEE operations, Sigmoid / tanh are ONNX Runtime's MLAS
//! approximations and dynamic quantization rounds half to even. So the result is ddddocr's, bit for
//! bit (xxt-core's `tests/ocr_samples.rs`).

use std::collections::HashMap;
use std::sync::Arc;

// ---- protobuf (just the wire format and the onnx.proto fields read below) ----

struct Reader<'a> {
    b: &'a [u8],
    p: usize,
}

enum Field<'a> {
    Varint(u64),
    Fixed32(u32),
    Fixed64,
    Bytes(&'a [u8]),
}

impl<'a> Reader<'a> {
    fn new(b: &'a [u8]) -> Self {
        Reader { b, p: 0 }
    }

    fn varint(&mut self) -> Result<u64, String> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = *self.b.get(self.p).ok_or("模型文件不完整")?;
            self.p += 1;
            v |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(v);
            }
        }
        Err("模型文件格式不对".into())
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.p.checked_add(n).filter(|&e| e <= self.b.len()).ok_or("模型文件不完整")?;
        let s = &self.b[self.p..end];
        self.p = end;
        Ok(s)
    }

    fn next(&mut self) -> Result<Option<(u32, Field<'a>)>, String> {
        if self.p >= self.b.len() {
            return Ok(None);
        }
        let key = self.varint()?;
        let num = (key >> 3) as u32;
        let f = match key & 7 {
            0 => Field::Varint(self.varint()?),
            1 => {
                self.take(8)?;
                Field::Fixed64
            }
            2 => {
                let n = self.varint()? as usize;
                Field::Bytes(self.take(n)?)
            }
            5 => Field::Fixed32(u32::from_le_bytes(self.take(4)?.try_into().unwrap_or_default())),
            _ => return Err("模型文件格式不对".into()),
        };
        Ok(Some((num, f)))
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// Repeated integers, packed or one per field.
fn push_ints(out: &mut Vec<i64>, f: &Field) -> Result<(), String> {
    match f {
        Field::Varint(v) => out.push(*v as i64),
        Field::Bytes(b) => {
            let mut r = Reader::new(b);
            while r.p < b.len() {
                out.push(r.varint()? as i64);
            }
        }
        _ => {}
    }
    Ok(())
}

fn push_floats(out: &mut Vec<f32>, f: &Field) {
    match f {
        Field::Fixed32(v) => out.push(f32::from_bits(*v)),
        Field::Bytes(b) => out.extend(b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c))),
        _ => {}
    }
}

const FLOAT: i64 = 1;
const UINT8: i64 = 2;
const INT8: i64 = 3;
const INT32: i64 = 6;
const INT64: i64 = 7;

#[derive(Clone, Debug, PartialEq)]
pub enum Data {
    F(Vec<f32>),
    U8(Vec<u8>),
    I8(Vec<i8>),
    I32(Vec<i32>),
    I64(Vec<i64>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tensor {
    pub shape: Vec<usize>,
    pub data: Data,
}

impl Tensor {
    pub fn f32(shape: Vec<usize>, v: Vec<f32>) -> Tensor {
        Tensor { shape, data: Data::F(v) }
    }

    fn len(&self) -> usize {
        match &self.data {
            Data::F(v) => v.len(),
            Data::U8(v) => v.len(),
            Data::I8(v) => v.len(),
            Data::I32(v) => v.len(),
            Data::I64(v) => v.len(),
        }
    }

    pub fn floats(&self) -> Result<&[f32], String> {
        match &self.data {
            Data::F(v) => Ok(v),
            _ => Err("模型数据类型不对（应为 float）".into()),
        }
    }

    fn ints64(&self) -> Result<&[i64], String> {
        match &self.data {
            Data::I64(v) => Ok(v),
            _ => Err("模型数据类型不对（应为 int64）".into()),
        }
    }

    /// A scalar zero point / integer as i32.
    fn scalar_i32(&self) -> Result<i32, String> {
        match &self.data {
            Data::U8(v) if v.len() == 1 => Ok(i32::from(v[0])),
            Data::I8(v) if v.len() == 1 => Ok(i32::from(v[0])),
            Data::I32(v) if v.len() == 1 => Ok(v[0]),
            _ => Err("不支持逐通道的零点".into()),
        }
    }

    fn parse(b: &[u8]) -> Result<(String, Tensor), String> {
        let mut r = Reader::new(b);
        let (mut name, mut dims, mut dt, mut raw) = (String::new(), Vec::new(), 0i64, &[][..]);
        let (mut fl, mut i32s, mut i64s) = (Vec::new(), Vec::new(), Vec::new());
        while let Some((n, f)) = r.next()? {
            match (n, &f) {
                (1, _) => push_ints(&mut dims, &f)?,
                (2, Field::Varint(v)) => dt = *v as i64,
                (4, _) => push_floats(&mut fl, &f),
                (5, _) => push_ints(&mut i32s, &f)?,
                (7, _) => push_ints(&mut i64s, &f)?,
                (8, Field::Bytes(s)) => name = text(s),
                (9, Field::Bytes(s)) => raw = s,
                _ => {}
            }
        }
        let shape: Vec<usize> = dims.iter().map(|&d| d.max(0) as usize).collect();
        let data = match dt {
            FLOAT if !raw.is_empty() => Data::F(raw.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect()),
            FLOAT => Data::F(fl),
            UINT8 if !raw.is_empty() => Data::U8(raw.to_vec()),
            UINT8 => Data::U8(i32s.iter().map(|&v| v as u8).collect()),
            INT8 if !raw.is_empty() => Data::I8(raw.iter().map(|&v| v as i8).collect()),
            INT8 => Data::I8(i32s.iter().map(|&v| v as i8).collect()),
            INT32 if !raw.is_empty() => Data::I32(raw.as_chunks::<4>().0.iter().map(|c| i32::from_le_bytes(*c)).collect()),
            INT32 => Data::I32(i32s.iter().map(|&v| v as i32).collect()),
            INT64 if !raw.is_empty() => Data::I64(raw.as_chunks::<8>().0.iter().map(|c| i64::from_le_bytes(*c)).collect()),
            INT64 => Data::I64(i64s),
            _ => return Err(format!("不支持的数据类型 {dt}（{name}）")),
        };
        let t = Tensor { shape, data };
        if t.len() != t.shape.iter().product::<usize>() {
            return Err(format!("{name} 的数据长度不对"));
        }
        Ok((name, t))
    }
}

#[derive(Clone, Debug, Default)]
struct Attr {
    i: i64,
    f: f32,
    s: String,
    ints: Vec<i64>,
    t: Option<Tensor>,
}

#[derive(Clone, Debug)]
struct Node {
    op: String,
    inputs: Vec<String>,
    outputs: Vec<String>,
    attrs: HashMap<String, Attr>,
}

impl Node {
    fn parse(b: &[u8]) -> Result<Node, String> {
        let mut r = Reader::new(b);
        let mut node = Node {
            op: String::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            attrs: HashMap::new(),
        };
        while let Some((n, f)) = r.next()? {
            if let Field::Bytes(s) = f {
                match n {
                    1 => node.inputs.push(text(s)),
                    2 => node.outputs.push(text(s)),
                    4 => node.op = text(s),
                    5 => {
                        let (name, a) = parse_attr(s)?;
                        node.attrs.insert(name, a);
                    }
                    _ => {}
                }
            }
        }
        Ok(node)
    }

    fn int(&self, name: &str, default: i64) -> i64 {
        self.attrs.get(name).map_or(default, |a| a.i)
    }

    fn ints(&self, name: &str) -> Vec<i64> {
        self.attrs.get(name).map(|a| a.ints.clone()).unwrap_or_default()
    }
}

fn parse_attr(b: &[u8]) -> Result<(String, Attr), String> {
    let mut r = Reader::new(b);
    let (mut name, mut a) = (String::new(), Attr::default());
    while let Some((n, f)) = r.next()? {
        match (n, &f) {
            (1, Field::Bytes(s)) => name = text(s),
            (2, Field::Fixed32(v)) => a.f = f32::from_bits(*v),
            (3, Field::Varint(v)) => a.i = *v as i64,
            (4, Field::Bytes(s)) => a.s = text(s),
            (5, Field::Bytes(s)) => a.t = Some(Tensor::parse(s)?.1),
            (8, _) => push_ints(&mut a.ints, &f)?,
            _ => {}
        }
    }
    Ok((name, a))
}

/// The parsed graph: nodes in file order (ONNX requires topological order) and the initializers.
pub struct Model {
    nodes: Vec<Node>,
    inits: HashMap<String, Arc<Tensor>>,
    pub input: String,
    pub output: String,
}

impl Model {
    pub fn parse(bytes: &[u8]) -> Result<Model, String> {
        let mut graph = None;
        let mut r = Reader::new(bytes);
        while let Some((n, f)) = r.next()? {
            if let (7, Field::Bytes(s)) = (n, f) {
                graph = Some(s);
            }
        }
        let g = graph.ok_or("模型没有计算图")?;
        let mut r = Reader::new(g);
        let (mut nodes, mut inits, mut inputs, mut outputs) = (Vec::new(), HashMap::new(), Vec::new(), Vec::new());
        while let Some((n, f)) = r.next()? {
            if let Field::Bytes(s) = f {
                match n {
                    1 => nodes.push(Node::parse(s)?),
                    5 => {
                        let (name, t) = Tensor::parse(s)?;
                        inits.insert(name, Arc::new(t));
                    }
                    11 | 12 => {
                        let mut vr = Reader::new(s);
                        let mut name = String::new();
                        while let Some((vn, vf)) = vr.next()? {
                            if let (1, Field::Bytes(v)) = (vn, vf) {
                                name = text(v);
                            }
                        }
                        if n == 11 { &mut inputs } else { &mut outputs }.push(name);
                    }
                    _ => {}
                }
            }
        }
        let input = inputs.into_iter().find(|i| !inits.contains_key(i)).ok_or("模型没有输入")?;
        let output = outputs.into_iter().next().ok_or("模型没有输出")?;
        for node in &nodes {
            if !SUPPORTED.contains(&node.op.as_str()) {
                return Err(format!("不支持的模型算子 {}", node.op));
            }
        }
        Ok(Model {
            nodes,
            inits,
            input,
            output,
        })
    }

    /// Run the graph on one input; returns the graph output.
    pub fn run(&self, input: Tensor) -> Result<Tensor, String> {
        let mut values: HashMap<&str, Arc<Tensor>> = HashMap::new();
        values.insert(self.input.as_str(), Arc::new(input));
        for node in &self.nodes {
            let ins: Vec<Option<Arc<Tensor>>> = node
                .inputs
                .iter()
                .map(|name| {
                    if name.is_empty() {
                        return Ok(None);
                    }
                    values
                        .get(name.as_str())
                        .or_else(|| self.inits.get(name))
                        .cloned()
                        .map(Some)
                        .ok_or_else(|| format!("缺少 {name}"))
                })
                .collect::<Result<_, String>>()?;
            let outs = eval(node, &ins).map_err(|e| format!("{}: {e}", node.op))?;
            for (name, t) in node.outputs.iter().zip(outs) {
                if !name.is_empty() {
                    values.insert(name.as_str(), Arc::new(t));
                }
            }
        }
        values
            .remove(self.output.as_str())
            .map(|t| Arc::try_unwrap(t).unwrap_or_else(|a| (*a).clone()))
            .ok_or_else(|| "模型没有产生输出".into())
    }
}

const SUPPORTED: &[&str] = &[
    "DynamicQuantizeLinear",
    "Mul",
    "Div",
    "Add",
    "Floor",
    "Cast",
    "ConvInteger",
    "Reshape",
    "Sigmoid",
    "Transpose",
    "Shape",
    "Gather",
    "Unsqueeze",
    "Concat",
    "ConstantOfShape",
    "DynamicQuantizeLSTM",
    "MatMulInteger",
];

// ---- operators ----

fn arg(ins: &[Option<Arc<Tensor>>], i: usize) -> Result<&Tensor, String> {
    ins.get(i)
        .and_then(|t| t.as_deref())
        .ok_or_else(|| format!("缺少第 {} 个输入", i + 1))
}

/// ONNX Runtime GetQuantizationParameter: (scale, zero point as a float).
pub fn quantize_params(data: &[f32]) -> (f32, f32) {
    let (mut lo, mut hi) = (0f32, 0f32);
    for &v in data {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    let scale = if hi == lo { 1.0 } else { (hi - lo) / 255.0 };
    (scale, (0f32 - lo / scale).clamp(0.0, 255.0).round_ties_even())
}

fn quantize_u8(x: f32, scale: f32, zp: f32) -> u8 {
    ((x / scale).round_ties_even() + zp).clamp(0.0, 255.0) as u8
}

/// Numpy-style broadcast of two shapes; for each output index, the flat index into a and into b.
fn broadcast(a: &[usize], b: &[usize]) -> Result<(Vec<usize>, Vec<usize>, Vec<usize>), String> {
    let rank = a.len().max(b.len());
    let pad = |s: &[usize]| -> Vec<usize> { std::iter::repeat_n(1, rank - s.len()).chain(s.iter().copied()).collect() };
    let (pa, pb) = (pad(a), pad(b));
    let mut out = Vec::with_capacity(rank);
    for (&x, &y) in pa.iter().zip(&pb) {
        if x != y && x != 1 && y != 1 {
            return Err(format!("形状 {a:?} 与 {b:?} 不能广播"));
        }
        out.push(if x == 1 { y } else { x });
    }
    let strides = |s: &[usize]| -> Vec<usize> {
        let mut st = vec![0; rank];
        let mut acc = 1;
        for d in (0..rank).rev() {
            st[d] = if s[d] == 1 { 0 } else { acc };
            acc *= s[d];
        }
        st
    };
    let (sa, sb) = (strides(&pa), strides(&pb));
    let n: usize = out.iter().product();
    let (mut ia, mut ib) = (Vec::with_capacity(n), Vec::with_capacity(n));
    let mut idx = vec![0usize; rank];
    for _ in 0..n {
        ia.push(idx.iter().zip(&sa).map(|(i, s)| i * s).sum());
        ib.push(idx.iter().zip(&sb).map(|(i, s)| i * s).sum());
        for d in (0..rank).rev() {
            idx[d] += 1;
            if idx[d] < out[d] {
                break;
            }
            idx[d] = 0;
        }
    }
    Ok((out, ia, ib))
}

fn binary(a: &Tensor, b: &Tensor, op: &str) -> Result<Tensor, String> {
    // the common case (same shape, or a scalar) without index tables
    fn apply<T: Copy>(x: &[T], y: &[T], ia: &[usize], ib: &[usize], f: impl Fn(T, T) -> T) -> Vec<T> {
        ia.iter().zip(ib).map(|(&i, &j)| f(x[i], y[j])).collect()
    }
    let (shape, ia, ib) = broadcast(&a.shape, &b.shape)?;
    let data = match (&a.data, &b.data, op) {
        (Data::F(x), Data::F(y), "Mul") => Data::F(apply(x, y, &ia, &ib, |p, q| p * q)),
        (Data::F(x), Data::F(y), "Add") => Data::F(apply(x, y, &ia, &ib, |p, q| p + q)),
        (Data::F(x), Data::F(y), "Div") => Data::F(apply(x, y, &ia, &ib, |p, q| p / q)),
        (Data::I32(x), Data::I32(y), "Add") => Data::I32(apply(x, y, &ia, &ib, i32::wrapping_add)),
        (Data::I32(x), Data::I32(y), "Mul") => Data::I32(apply(x, y, &ia, &ib, i32::wrapping_mul)),
        (Data::I64(x), Data::I64(y), "Mul") => Data::I64(apply(x, y, &ia, &ib, i64::wrapping_mul)),
        (Data::I64(x), Data::I64(y), "Add") => Data::I64(apply(x, y, &ia, &ib, i64::wrapping_add)),
        _ => return Err("不支持的数据类型组合".into()),
    };
    Ok(Tensor { shape, data })
}

/// Integer weights (uint8 or int8) minus their zero point.
fn minus_zero(t: &Tensor, zp: i32) -> Result<Vec<i32>, String> {
    Ok(match &t.data {
        Data::U8(v) => v.iter().map(|&x| i32::from(x) - zp).collect(),
        Data::I8(v) => v.iter().map(|&x| i32::from(x) - zp).collect(),
        _ => return Err("权重应为 8 位整数".into()),
    })
}

fn conv_integer(node: &Node, ins: &[Option<Arc<Tensor>>]) -> Result<Tensor, String> {
    let x = arg(ins, 0)?;
    let w = arg(ins, 1)?;
    let xzp = ins.get(2).and_then(|t| t.as_deref()).map_or(Ok(0), Tensor::scalar_i32)?;
    let wzp = ins.get(3).and_then(|t| t.as_deref()).map_or(Ok(0), Tensor::scalar_i32)?;
    let Data::U8(xd) = &x.data else {
        return Err("输入应为 uint8".into());
    };
    let wd = minus_zero(w, wzp)?;
    if node.int("group", 1) != 1 || node.ints("dilations").iter().any(|&d| d != 1) || x.shape.len() != 4 || w.shape.len() != 4 {
        return Err("不支持的卷积设置".into());
    }
    let (n, c, h, wd_) = (x.shape[0], x.shape[1], x.shape[2], x.shape[3]);
    let (oc, ic, kh, kw) = (w.shape[0], w.shape[1], w.shape[2], w.shape[3]);
    if ic != c || n != 1 {
        return Err("卷积通道数不对".into());
    }
    let pads = node.ints("pads");
    let (pt, pl, pb, pr) = match pads.as_slice() {
        [] => (0, 0, 0, 0),
        [a, b, c, d] => (*a as usize, *b as usize, *c as usize, *d as usize),
        _ => return Err("不支持的 pads".into()),
    };
    let strides = node.ints("strides");
    let (sh, sw) = match strides.as_slice() {
        [] => (1, 1),
        [a, b] => (*a as usize, *b as usize),
        _ => return Err("不支持的 strides".into()),
    };
    let oh = (h + pt + pb - kh) / sh + 1;
    let ow = (wd_ + pl + pr - kw) / sw + 1;
    let (k, p) = (ic * kh * kw, oh * ow);
    // im2col of (x - zero point); padding is the zero point (contributes 0), as in ONNX Runtime
    let mut col = vec![0i32; k * p];
    for ci in 0..ic {
        for ky in 0..kh {
            for kx in 0..kw {
                let row = &mut col[((ci * kh + ky) * kw + kx) * p..][..p];
                for oy in 0..oh {
                    let iy = (oy * sh + ky) as isize - pt as isize;
                    if iy < 0 || iy >= h as isize {
                        continue;
                    }
                    let src = &xd[(ci * h + iy as usize) * wd_..][..wd_];
                    for ox in 0..ow {
                        let ix = (ox * sw + kx) as isize - pl as isize;
                        if ix >= 0 && (ix as usize) < wd_ {
                            row[oy * ow + ox] = i32::from(src[ix as usize]) - xzp;
                        }
                    }
                }
            }
        }
    }
    let mut out = vec![0i32; oc * p];
    for o in 0..oc {
        let acc = &mut out[o * p..(o + 1) * p];
        let wrow = &wd[o * k..(o + 1) * k];
        for (kk, &wv) in wrow.iter().enumerate() {
            if wv == 0 {
                continue;
            }
            let src = &col[kk * p..(kk + 1) * p];
            acc.iter_mut().zip(src).for_each(|(s, &v)| *s += wv * v);
        }
    }
    Ok(Tensor {
        shape: vec![1, oc, oh, ow],
        data: Data::I32(out),
    })
}

fn matmul_integer(ins: &[Option<Arc<Tensor>>]) -> Result<Tensor, String> {
    let a = arg(ins, 0)?;
    let b = arg(ins, 1)?;
    let azp = ins.get(2).and_then(|t| t.as_deref()).map_or(Ok(0), Tensor::scalar_i32)?;
    let bzp = ins.get(3).and_then(|t| t.as_deref()).map_or(Ok(0), Tensor::scalar_i32)?;
    let Data::U8(ad) = &a.data else {
        return Err("输入应为 uint8".into());
    };
    if b.shape.len() != 2 || a.shape.last() != Some(&b.shape[0]) {
        return Err(format!("矩阵形状不对：{:?} × {:?}", a.shape, b.shape));
    }
    let (k, n) = (b.shape[0], b.shape[1]);
    let m = ad.len() / k;
    let bz = minus_zero(b, bzp)?;
    let mut out = vec![0i32; m * n];
    for i in 0..m {
        let acc = &mut out[i * n..(i + 1) * n];
        for kk in 0..k {
            let av = i32::from(ad[i * k + kk]) - azp;
            if av == 0 {
                continue;
            }
            acc.iter_mut().zip(&bz[kk * n..(kk + 1) * n]).for_each(|(s, &v)| *s += av * v);
        }
    }
    let mut shape = a.shape.clone();
    *shape.last_mut().unwrap_or(&mut 0) = n;
    Ok(Tensor {
        shape,
        data: Data::I32(out),
    })
}

fn transpose(t: &Tensor, perm: &[usize]) -> Result<Tensor, String> {
    let rank = t.shape.len();
    if perm.len() != rank {
        return Err("转置维度不对".into());
    }
    let shape: Vec<usize> = perm.iter().map(|&p| t.shape[p]).collect();
    let mut in_strides = vec![1usize; rank];
    for d in (0..rank.saturating_sub(1)).rev() {
        in_strides[d] = in_strides[d + 1] * t.shape[d + 1];
    }
    let n: usize = shape.iter().product();
    let mut src = Vec::with_capacity(n);
    let mut idx = vec![0usize; rank];
    for _ in 0..n {
        src.push(idx.iter().zip(perm).map(|(&i, &p)| i * in_strides[p]).sum::<usize>());
        for d in (0..rank).rev() {
            idx[d] += 1;
            if idx[d] < shape[d] {
                break;
            }
            idx[d] = 0;
        }
    }
    fn pick<T: Copy>(v: &[T], src: &[usize]) -> Vec<T> {
        src.iter().map(|&i| v[i]).collect()
    }
    let data = match &t.data {
        Data::F(v) => Data::F(pick(v, &src)),
        Data::U8(v) => Data::U8(pick(v, &src)),
        Data::I8(v) => Data::I8(pick(v, &src)),
        Data::I32(v) => Data::I32(pick(v, &src)),
        Data::I64(v) => Data::I64(pick(v, &src)),
    };
    Ok(Tensor { shape, data })
}

fn eval(node: &Node, ins: &[Option<Arc<Tensor>>]) -> Result<Vec<Tensor>, String> {
    Ok(match node.op.as_str() {
        "DynamicQuantizeLinear" => {
            let x = arg(ins, 0)?;
            let xs = x.floats()?;
            let (scale, zp) = quantize_params(xs);
            let q = xs.iter().map(|&v| quantize_u8(v, scale, zp)).collect();
            vec![
                Tensor {
                    shape: x.shape.clone(),
                    data: Data::U8(q),
                },
                Tensor::f32(vec![], vec![scale]),
                Tensor {
                    shape: vec![],
                    data: Data::U8(vec![zp as u8]),
                },
            ]
        }
        "Mul" | "Add" | "Div" => vec![binary(arg(ins, 0)?, arg(ins, 1)?, &node.op)?],
        "Floor" => {
            let x = arg(ins, 0)?;
            vec![Tensor::f32(x.shape.clone(), x.floats()?.iter().map(|v| v.floor()).collect())]
        }
        "Sigmoid" => {
            let x = arg(ins, 0)?;
            vec![Tensor::f32(
                x.shape.clone(),
                x.floats()?.iter().map(|&v| mlas_logistic(v)).collect(),
            )]
        }
        "Cast" => {
            let x = arg(ins, 0)?;
            let data = match (node.int("to", 0), &x.data) {
                (INT32, Data::F(v)) => Data::I32(v.iter().map(|&f| f as i32).collect()),
                (FLOAT, Data::I32(v)) => Data::F(v.iter().map(|&i| i as f32).collect()),
                (FLOAT, Data::F(v)) => Data::F(v.clone()),
                (to, _) => return Err(format!("不支持转换到类型 {to}")),
            };
            vec![Tensor {
                shape: x.shape.clone(),
                data,
            }]
        }
        "Reshape" => {
            let x = arg(ins, 0)?;
            let spec = arg(ins, 1)?.ints64()?;
            let total = x.len();
            let mut shape: Vec<usize> = spec
                .iter()
                .enumerate()
                .map(|(i, &d)| match d {
                    0 => x.shape.get(i).copied().unwrap_or(1),
                    -1 => 0,
                    d => d as usize,
                })
                .collect();
            if let Some(pos) = spec.iter().position(|&d| d == -1) {
                let known: usize = shape.iter().enumerate().filter(|&(i, _)| i != pos).map(|(_, &d)| d).product();
                shape[pos] = total.checked_div(known).unwrap_or(0);
            }
            if shape.iter().product::<usize>() != total {
                return Err(format!("不能把 {:?} 变成 {spec:?}", x.shape));
            }
            vec![Tensor {
                shape,
                data: x.data.clone(),
            }]
        }
        "ConvInteger" => vec![conv_integer(node, ins)?],
        "MatMulInteger" => vec![matmul_integer(ins)?],
        "Transpose" => {
            let x = arg(ins, 0)?;
            let perm: Vec<usize> = node.ints("perm").iter().map(|&p| p as usize).collect();
            let perm = if perm.is_empty() {
                (0..x.shape.len()).rev().collect()
            } else {
                perm
            };
            vec![transpose(x, &perm)?]
        }
        "Shape" => {
            let x = arg(ins, 0)?;
            vec![Tensor {
                shape: vec![x.shape.len()],
                data: Data::I64(x.shape.iter().map(|&d| d as i64).collect()),
            }]
        }
        "Gather" => {
            let x = arg(ins, 0)?;
            let idx = arg(ins, 1)?.ints64()?;
            if node.int("axis", 0) != 0 || x.shape.len() != 1 {
                return Err("只支持一维 Gather".into());
            }
            let v = x.ints64()?;
            let len = v.len() as i64;
            let picked = idx
                .iter()
                .map(|&i| {
                    let i = if i < 0 { i + len } else { i };
                    v.get(i as usize).copied().ok_or("Gather 下标越界")
                })
                .collect::<Result<Vec<_>, _>>()?;
            vec![Tensor {
                shape: arg(ins, 1)?.shape.clone(),
                data: Data::I64(picked),
            }]
        }
        "Unsqueeze" => {
            let x = arg(ins, 0)?;
            let mut shape = x.shape.clone();
            let mut axes = node.ints("axes");
            if axes.is_empty() {
                axes = arg(ins, 1)?.ints64()?.to_vec();
            }
            let rank = (shape.len() + axes.len()) as i64;
            let mut axes: Vec<usize> = axes.iter().map(|&a| if a < 0 { a + rank } else { a } as usize).collect();
            axes.sort_unstable();
            for a in axes {
                shape.insert(a.min(shape.len()), 1);
            }
            vec![Tensor {
                shape,
                data: x.data.clone(),
            }]
        }
        "Concat" => {
            if node.int("axis", 0) != 0 {
                return Err("只支持第 0 维拼接".into());
            }
            let mut v = Vec::new();
            for i in 0..ins.len() {
                let t = arg(ins, i)?;
                if t.shape.len() != 1 {
                    return Err("只支持一维拼接".into());
                }
                v.extend_from_slice(t.ints64()?);
            }
            vec![Tensor {
                shape: vec![v.len()],
                data: Data::I64(v),
            }]
        }
        "ConstantOfShape" => {
            let shape: Vec<usize> = arg(ins, 0)?.ints64()?.iter().map(|&d| d.max(0) as usize).collect();
            let n = shape.iter().product();
            let value = node.attrs.get("value").and_then(|a| a.t.as_ref());
            let data = match value.map(|t| &t.data) {
                None => Data::F(vec![0.0; n]),
                Some(Data::F(v)) => Data::F(vec![v.first().copied().unwrap_or(0.0); n]),
                Some(Data::I64(v)) => Data::I64(vec![v.first().copied().unwrap_or(0); n]),
                Some(Data::I32(v)) => Data::I32(vec![v.first().copied().unwrap_or(0); n]),
                Some(_) => return Err("不支持的填充类型".into()),
            };
            vec![Tensor { shape, data }]
        }
        "DynamicQuantizeLSTM" => lstm(node, ins, mlas_logistic, mlas_tanh)?,
        other => return Err(format!("不支持的算子 {other}")),
    })
}

/// com.microsoft DynamicQuantizeLSTM the way ONNX Runtime computes it: X and the hidden state are
/// quantized to uint8 on the fly (per tensor), int8 weights per direction, integer products, gate
/// order i o f c, no peepholes, zero initial state.
fn lstm(node: &Node, ins: &[Option<Arc<Tensor>>], sigmoid: fn(f32) -> f32, tanh: fn(f32) -> f32) -> Result<Vec<Tensor>, String> {
    let x = arg(ins, 0)?;
    let wq = arg(ins, 1)?;
    let rq = arg(ins, 2)?;
    let b = arg(ins, 3)?.floats()?;
    if node.attrs.get("direction").map(|a| a.s.as_str()) != Some("bidirectional")
        || node.int("input_forget", 0) != 0
        || ins.get(4).is_some_and(Option::is_some)
        || ins.get(7).is_some_and(Option::is_some)
    {
        return Err("不支持的 LSTM 设置".into());
    }
    for i in [5, 6] {
        if let Some(Some(t)) = ins.get(i) {
            if t.floats()?.iter().any(|&v| v != 0.0) {
                return Err("不支持非零的 LSTM 初始状态".into());
            }
        }
    }
    let hs = node.int("hidden_size", 0) as usize;
    let (Data::I8(w), Data::I8(r)) = (&wq.data, &rq.data) else {
        return Err("LSTM 权重应为 int8".into());
    };
    let (dirs, inp) = (wq.shape[0], wq.shape[1]);
    let w_scale = arg(ins, 8)?.floats()?;
    let r_scale = arg(ins, 10)?.floats()?;
    let zeros = |i: usize| -> Result<Vec<i32>, String> {
        Ok(match &arg(ins, i)?.data {
            Data::I8(v) => v.iter().map(|&z| i32::from(z)).collect(),
            Data::U8(v) => v.iter().map(|&z| i32::from(z)).collect(),
            _ => return Err("LSTM 零点类型不对".into()),
        })
    };
    let (w_zero, r_zero) = (zeros(9)?, zeros(11)?);
    if w_scale.len() != dirs || r_scale.len() != dirs || w_zero.len() != dirs || r_zero.len() != dirs {
        return Err("不支持逐通道量化".into());
    }
    if x.shape.len() != 3 || x.shape[1] != 1 || x.shape[2] != inp || dirs != 2 {
        return Err(format!("LSTM 输入形状不对：{:?}", x.shape));
    }
    let h4 = 4 * hs;
    let steps = x.shape[0];
    let xv = x.floats()?;
    let mut y = vec![0f32; steps * dirs * hs];
    let quantize = |data: &[f32]| -> (Vec<i32>, f32) {
        let (scale, zp) = quantize_params(data);
        (
            data.iter().map(|&v| i32::from(quantize_u8(v, scale, zp)) - zp as i32).collect(),
            scale,
        )
    };
    let (xq, xs) = quantize(xv);
    for d in 0..dirs {
        let wd: Vec<i32> = w[d * inp * h4..(d + 1) * inp * h4]
            .iter()
            .map(|&v| i32::from(v) - w_zero[d])
            .collect();
        let rd: Vec<i32> = r[d * hs * h4..(d + 1) * hs * h4]
            .iter()
            .map(|&v| i32::from(v) - r_zero[d])
            .collect();
        let bias: Vec<f32> = (0..h4).map(|j| b[d * 2 * h4 + j] + b[d * 2 * h4 + h4 + j]).collect();
        let xmul = xs * w_scale[d];
        let mut xw = vec![0f32; steps * h4];
        for t in 0..steps {
            let mut acc = vec![0i32; h4];
            for k in 0..inp {
                let a = xq[t * inp + k];
                if a != 0 {
                    acc.iter_mut().zip(&wd[k * h4..(k + 1) * h4]).for_each(|(s, &v)| *s += a * v);
                }
            }
            for j in 0..h4 {
                xw[t * h4 + j] = acc[j] as f32 * xmul;
            }
        }
        let (mut h, mut c) = (vec![0f32; hs], vec![0f32; hs]);
        for n in 0..steps {
            let t = if d == 0 { n } else { steps - 1 - n };
            let (hq, hscale) = quantize(&h);
            let hmul = hscale * r_scale[d];
            let mut acc = vec![0i32; h4];
            for k in 0..hs {
                let a = hq[k];
                if a != 0 {
                    acc.iter_mut().zip(&rd[k * h4..(k + 1) * h4]).for_each(|(s, &v)| *s += a * v);
                }
            }
            let gate = |j: usize| acc[j] as f32 * hmul + xw[t * h4 + j] + bias[j];
            for u in 0..hs {
                let i = sigmoid(gate(u));
                let o = sigmoid(gate(hs + u));
                let f = sigmoid(gate(2 * hs + u));
                let g = tanh(gate(3 * hs + u));
                c[u] = c[u] * f + i * g;
                h[u] = o * tanh(c[u]);
            }
            y[(t * dirs + d) * hs..(t * dirs + d + 1) * hs].copy_from_slice(&h);
        }
    }
    // Y_h / Y_c are not used by the model
    Ok(vec![
        Tensor::f32(vec![steps, dirs, 1, hs], y),
        Tensor::f32(vec![dirs, 1, hs], vec![0.0; dirs * hs]),
        Tensor::f32(vec![dirs, 1, hs], vec![0.0; dirs * hs]),
    ])
}

/// ONNX Runtime's logistic on x64 with AVX2/FMA (MlasComputeLogisticF32KernelFma3): a rational
/// approximation, fused multiply-adds, only clamped below at 0. An exact sigmoid differs in the
/// last bit, which is enough to change a close captcha character.
pub fn mlas_logistic(x: f32) -> f32 {
    let v = x.clamp(-18.0, 18.0);
    let x2 = v * v;
    let mut p = x2.mul_add(4.370_31e-11, 1.156_273_2e-7);
    p = x2.mul_add(p, 6.085_749e-5);
    p = x2.mul_add(p, 8.513_771e-3);
    p = x2.mul_add(p, 2.482_879_5e-1);
    let mut q = x2.mul_add(6.102_473_7e-13, 5.761_021_4e-9);
    q = x2.mul_add(q, 6.291_068e-6);
    q = x2.mul_add(q, 1.701_988_2e-3);
    q = x2.mul_add(q, 1.168_176_5e-1);
    q = x2.mul_add(q, 9.931_519e-1);
    p *= v;
    (p / q + 0.5).max(0.0)
}

/// ONNX Runtime's tanh (MlasComputeTanhF32KernelFma3).
pub fn mlas_tanh(x: f32) -> f32 {
    let v = x.clamp(-9.0, 9.0);
    let x2 = v * v;
    let mut p = x2.mul_add(-2.760_768_4e-16, 2.000_188e-13);
    p = x2.mul_add(p, -8.604_672e-11);
    p = x2.mul_add(p, 5.122_297_3e-8);
    p = x2.mul_add(p, 1.485_722_35e-5);
    p = x2.mul_add(p, 6.372_619_5e-4);
    p = x2.mul_add(p, 4.893_524_6e-3);
    let mut q = x2.mul_add(1.198_258_4e-6, 1.185_347_1e-4);
    q = x2.mul_add(q, 2.268_434_7e-3);
    q = x2.mul_add(q, 4.893_525e-3);
    p *= v;
    p / q
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broadcast_scalar_and_channels() {
        let a = Tensor {
            shape: vec![1, 2, 1, 2],
            data: Data::I32(vec![1, 2, 3, 4]),
        };
        let b = Tensor {
            shape: vec![1, 2, 1, 1],
            data: Data::I32(vec![10, 20]),
        };
        assert_eq!(binary(&a, &b, "Add").unwrap().data, Data::I32(vec![11, 12, 23, 24]));
        let s = Tensor::f32(vec![], vec![2.0]);
        let f = Tensor::f32(vec![3], vec![1.0, 2.0, 3.0]);
        assert_eq!(binary(&f, &s, "Mul").unwrap().data, Data::F(vec![2.0, 4.0, 6.0]));
    }

    #[test]
    fn transpose_matches_numpy() {
        // shape [2, 3] -> [3, 2]
        let t = Tensor {
            shape: vec![2, 3],
            data: Data::I64(vec![0, 1, 2, 3, 4, 5]),
        };
        let r = transpose(&t, &[1, 0]).unwrap();
        assert_eq!(r.shape, vec![3, 2]);
        assert_eq!(r.data, Data::I64(vec![0, 3, 1, 4, 2, 5]));
    }

    #[test]
    fn quantize_rounds_half_to_even() {
        let (scale, zp) = quantize_params(&[0.0, 255.0]);
        assert_eq!((scale, zp), (1.0, 0.0));
        assert_eq!(quantize_u8(2.5, 1.0, 0.0), 2);
        assert_eq!(quantize_u8(3.5, 1.0, 0.0), 4);
        assert_eq!(quantize_params(&[0.0, 0.0]), (1.0, 0.0));
    }

    #[test]
    fn rejects_truncated_protobuf() {
        assert!(Model::parse(&[0x3a, 0x10, 0x0a]).is_err());
    }
}
