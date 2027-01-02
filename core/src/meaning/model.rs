//! The two kinds of model file (.glsm), which cmd/glossa-models writes:
//!
//!   "GLSM1\n", a little-endian uint32 header length, the header as JSON,
//!   the vocabulary as one token per line (header.vocab lines), then the numbers.
//!
//! A static model (Model2Vec) is header.rows float32 scales and header.rows*header.dim int8
//! values: a text's fingerprint is the average of its tokens' rows, scaled to length one. A BERT
//! model (all-MiniLM-L6-v2) is header.tensors in order, a 2-D tensor as one float32 scale per row
//! followed by its int8 values and anything else as float32; fingerprints are the mean of the
//! last layer's token vectors, scaled to length one, as sentence-transformers makes them.

use super::tokenizer::Tokenizer;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::collections::HashMap;
use std::io::{BufRead, Read};

const MAGIC: &[u8] = b"GLSM1\n";
/// How many tokens of a text a static model reads, as Model2Vec does by default.
const MAX_TOKENS: usize = 512;

#[derive(Deserialize, Default)]
#[serde(default)]
struct Header {
    kind: String,
    dim: usize,
    rows: usize,
    vocab: usize,
    layers: usize,
    heads: usize,
    eps: f64,
    max_len: usize,
    tensors: Vec<Named>,
}

#[derive(Deserialize)]
struct Named {
    name: String,
    shape: Vec<usize>,
}

fn fail(e: impl std::fmt::Display) -> String {
    format!("meaning: {e}")
}

fn head<H: DeserializeOwned>(r: &mut impl Read, longest: usize) -> Result<H, String> {
    let mut magic = [0; 6];
    if r.read_exact(&mut magic).is_err() || magic != MAGIC {
        return Err("meaning: not a model file".into());
    }
    let mut n = [0; 4];
    r.read_exact(&mut n).map_err(fail)?;
    let n = u32::from_le_bytes(n) as usize;
    if n > longest {
        return Err("meaning: model header too long".into());
    }
    let mut raw = vec![0; n];
    r.read_exact(&mut raw).map_err(fail)?;
    serde_json::from_slice(&raw).map_err(fail)
}

fn vocabulary(r: &mut impl BufRead, n: usize) -> Result<Vec<String>, String> {
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let mut line = Vec::new();
        r.read_until(b'\n', &mut line).map_err(fail)?;
        if line.pop() != Some(b'\n') {
            return Err("meaning: unexpected end of model".into());
        }
        out.push(String::from_utf8_lossy(&line).into_owned());
    }
    Ok(out)
}

fn floats(r: &mut impl Read, n: usize) -> Result<Vec<f32>, String> {
    let mut raw = vec![0; n * 4];
    r.read_exact(&mut raw).map_err(fail)?;
    Ok(raw
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect())
}

fn bytes(r: &mut impl Read, n: usize) -> Result<Vec<i8>, String> {
    let mut raw = vec![0; n];
    r.read_exact(&mut raw).map_err(fail)?;
    Ok(raw.into_iter().map(|b| b as i8).collect())
}

/// Scales v to length one.
fn unit(mut v: Vec<f32>) -> Vec<f32> {
    let sum: f64 = v.iter().map(|&x| f64::from(x) * f64::from(x)).sum();
    if sum != 0.0 {
        let inv = (1.0 / sum.sqrt()) as f32;
        v.iter_mut().for_each(|x| *x *= inv);
    }
    v
}

/// The cosine similarity of two fingerprints of length one: 1 is the same meaning.
pub fn similarity(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

pub struct Static {
    pub dim: usize,
    tok: Tokenizer,
    scales: Vec<f32>,
    values: Vec<i8>,
}

impl Static {
    pub fn read(mut r: impl BufRead) -> Result<Static, String> {
        let h: Header = head(&mut r, 1 << 16)?;
        if h.kind != "static"
            || h.dim == 0
            || h.rows == 0
            || h.rows > 1 << 22
            || h.dim > 4096
            || h.vocab != h.rows
        {
            return Err("meaning: unexpected model".into());
        }
        let vocab = vocabulary(&mut r, h.vocab)?;
        let scales = floats(&mut r, h.rows)?;
        let values = bytes(&mut r, h.rows * h.dim)?;
        Ok(Static {
            dim: h.dim,
            tok: Tokenizer::new(vocab),
            scales,
            values,
        })
    }

    /// The text's fingerprint, or None when no token is known.
    pub fn embed(&self, text: &str) -> Option<Vec<f32>> {
        let mut out = vec![0f32; self.dim];
        let mut n = 0;
        for id in self.tok.ids(text).into_iter().flatten() {
            // Model2Vec leaves unknown words out.
            if Some(id) == self.tok.unk {
                continue;
            }
            if n == MAX_TOKENS {
                break;
            }
            n += 1;
            let row = &self.values[id * self.dim..(id + 1) * self.dim];
            let scale = self.scales[id];
            for (o, &q) in out.iter_mut().zip(row) {
                *o += f32::from(q) * scale;
            }
        }
        (n > 0).then(|| unit(out))
    }
}

#[derive(Default)]
struct Tensor {
    rows: usize,
    cols: usize,
    /// 2-D only, as q.
    scales: Vec<f32>,
    q: Vec<i8>,
    /// 1-D only.
    f: Vec<f32>,
}

impl Tensor {
    fn add_row(&self, i: usize, to: &mut [f32]) {
        let scale = self.scales[i];
        let row = &self.q[i * self.cols..(i + 1) * self.cols];
        for (o, &q) in to.iter_mut().zip(row) {
            *o += f32::from(q) * scale;
        }
    }
}

struct Linear<'a> {
    weight: &'a Tensor,
    bias: &'a [f32],
}

impl Linear<'_> {
    /// Output column o of x (rows of weight.cols) times the weight's transpose plus the bias.
    fn column(&self, x: &[f32], o: usize, to: &mut [f32]) {
        let n = self.weight.cols;
        let row = &self.weight.q[o * n..(o + 1) * n];
        let scale = self.weight.scales[o];
        for (xi, y) in x.chunks_exact(n).zip(to) {
            let mut sum = 0f32;
            for (&a, &q) in xi.iter().zip(row) {
                sum += a * f32::from(q);
            }
            *y = sum * scale + self.bias[o];
        }
    }
}

/// Calls work for each n-long piece of out with its number, spread over the processors.
fn spread(out: &mut [f32], n: usize, work: impl Fn(usize, &mut [f32]) + Sync) {
    let pieces = out.len() / n;
    // The web build has no threads.
    let workers = std::thread::available_parallelism().map_or(1, |p| p.get().min(pieces));
    if workers <= 1 {
        out.chunks_mut(n).enumerate().for_each(|(i, c)| work(i, c));
        return;
    }
    let each = pieces.div_ceil(workers);
    let work = &work;
    std::thread::scope(|s| {
        for (k, part) in out.chunks_mut(each * n).enumerate() {
            s.spawn(move || {
                for (i, c) in part.chunks_mut(n).enumerate() {
                    work(k * each + i, c);
                }
            });
        }
    });
}

unsafe extern "C" {
    // From the C library, which every target links.
    safe fn erf(x: f64) -> f64;
}

/// A small transformer encoder run with 8-bit weights.
pub struct Bert {
    dim: usize,
    layers: usize,
    heads: usize,
    eps: f64,
    max_len: usize,
    tok: Tokenizer,
    cls: usize,
    sep: usize,
    tensors: HashMap<String, Tensor>,
}

impl Bert {
    pub fn read(mut r: impl BufRead) -> Result<Bert, String> {
        let h: Header = head(&mut r, 1 << 20)?;
        if h.kind != "bert"
            || h.dim == 0
            || h.heads == 0
            || h.dim % h.heads != 0
            || h.layers == 0
            || h.max_len < 3
            || h.vocab == 0
            || h.vocab > 1 << 20
        {
            return Err("meaning: unexpected model".into());
        }
        let tok = Tokenizer::new(vocabulary(&mut r, h.vocab)?);
        let mut tensors = HashMap::new();
        for d in &h.tensors {
            let t = match d.shape[..] {
                [rows, cols] => {
                    let size = rows.checked_mul(cols).filter(|&s| s <= 1 << 26);
                    let Some(size) = size.filter(|&s| s > 0) else {
                        return Err(format!("meaning: tensor {} is too big", d.name));
                    };
                    Tensor {
                        rows,
                        cols,
                        scales: floats(&mut r, rows)?,
                        q: bytes(&mut r, size)?,
                        ..Tensor::default()
                    }
                }
                [cols] if cols > 0 && cols <= 1 << 20 => Tensor {
                    cols,
                    f: floats(&mut r, cols)?,
                    ..Tensor::default()
                },
                _ => return Err(format!("meaning: tensor {} has a wrong shape", d.name)),
            };
            tensors.insert(d.name.clone(), t);
        }
        let cls = tok.id("[CLS]").ok_or("meaning: no [CLS] token")?;
        let sep = tok.id("[SEP]").ok_or("meaning: no [SEP] token")?;
        let bert = Bert {
            dim: h.dim,
            layers: h.layers,
            heads: h.heads,
            eps: h.eps,
            max_len: h.max_len,
            tok,
            cls,
            sep,
            tensors,
        };
        bert.check(h.vocab)?;
        Ok(bert)
    }

    /// Every tensor the encoder uses is there with the right shape, so that embed cannot fail.
    fn check(&self, vocab: usize) -> Result<(), String> {
        let d = self.dim;
        let ffn = self
            .tensors
            .get("encoder.layer.0.intermediate.dense.weight")
            .map_or(0, |t| t.rows);
        // rows is None for 1-D; a table may have more rows than asked, a layer's weights not.
        let need = |name: &str, rows: Option<usize>, cols: usize, table: bool| {
            let ok = self.tensors.get(name).is_some_and(|t| {
                t.cols == cols
                    && match rows {
                        None => t.q.is_empty(),
                        Some(r) => !t.q.is_empty() && (t.rows == r || table && t.rows > r),
                    }
            });
            ok.then_some(())
                .ok_or_else(|| format!("meaning: tensor {name} is missing or the wrong shape"))
        };
        need("embeddings.word_embeddings.weight", Some(vocab), d, true)?;
        need(
            "embeddings.position_embeddings.weight",
            Some(self.max_len),
            d,
            true,
        )?;
        need("embeddings.token_type_embeddings.weight", Some(1), d, true)?;
        need("embeddings.LayerNorm.weight", None, d, false)?;
        need("embeddings.LayerNorm.bias", None, d, false)?;
        for l in 0..self.layers {
            let linear = |name: &str, out: usize, into: usize| {
                let p = format!("encoder.layer.{l}.{name}");
                need(&format!("{p}.weight"), Some(out), into, false)?;
                need(&format!("{p}.bias"), None, out, false)
            };
            linear("attention.self.query", d, d)?;
            linear("attention.self.key", d, d)?;
            linear("attention.self.value", d, d)?;
            linear("attention.output.dense", d, d)?;
            linear("intermediate.dense", ffn.max(1), d)?;
            linear("output.dense", d, ffn)?;
            for name in ["attention.output.LayerNorm", "output.LayerNorm"] {
                need(&format!("encoder.layer.{l}.{name}.weight"), None, d, false)?;
                need(&format!("encoder.layer.{l}.{name}.bias"), None, d, false)?;
            }
        }
        Ok(())
    }

    fn t(&self, name: &str) -> &Tensor {
        &self.tensors[name]
    }

    /// The text's fingerprint: dim numbers of length one.
    pub fn embed(&self, text: &str) -> Vec<f32> {
        let mut ids = vec![Some(self.cls)];
        ids.extend(self.tok.ids(text));
        ids.truncate(self.max_len - 1);
        ids.push(Some(self.sep));
        let (n, d) = (ids.len(), self.dim);
        let mut x = vec![0f32; n * d];
        let word = self.t("embeddings.word_embeddings.weight");
        let pos = self.t("embeddings.position_embeddings.weight");
        let kind = self.t("embeddings.token_type_embeddings.weight");
        for (i, (id, row)) in ids.into_iter().zip(x.chunks_exact_mut(d)).enumerate() {
            if let Some(id) = id.or(self.tok.unk) {
                word.add_row(id, row);
            }
            pos.add_row(i, row);
            kind.add_row(0, row);
        }
        self.norm(&mut x, "embeddings.LayerNorm");
        for l in 0..self.layers {
            x = self.layer(&x, n, &format!("encoder.layer.{l}."));
        }
        let mut out = vec![0f32; d];
        for row in x.chunks_exact(d) {
            out.iter_mut().zip(row).for_each(|(o, v)| *o += v);
        }
        unit(out)
    }

    /// LayerNorm of each token's vector, in place.
    fn norm(&self, x: &mut [f32], name: &str) {
        let g = &self.t(&format!("{name}.weight")).f;
        let beta = &self.t(&format!("{name}.bias")).f;
        let d = self.dim as f64;
        for row in x.chunks_exact_mut(self.dim) {
            let mean = row.iter().map(|&v| f64::from(v)).sum::<f64>() / d;
            let var: f64 = row.iter().map(|&v| (f64::from(v) - mean).powi(2)).sum();
            let inv = 1.0 / (var / d + self.eps).sqrt();
            for (j, v) in row.iter_mut().enumerate() {
                *v = ((f64::from(*v) - mean) * inv) as f32 * g[j] + beta[j];
            }
        }
    }

    fn linear(&self, x: &[f32], n: usize, name: &str) -> Vec<f32> {
        let l = Linear {
            weight: self.t(&format!("{name}.weight")),
            bias: &self.t(&format!("{name}.bias")).f,
        };
        let out = l.weight.rows;
        let mut columns = vec![0f32; n * out];
        spread(&mut columns, n, |o, to| l.column(x, o, to));
        let mut y = vec![0f32; n * out];
        for (o, column) in columns.chunks_exact(n).enumerate() {
            for (i, &v) in column.iter().enumerate() {
                y[i * out + o] = v;
            }
        }
        y
    }

    fn layer(&self, x: &[f32], n: usize, p: &str) -> Vec<f32> {
        let d = self.dim;
        let head = d / self.heads;
        let q = self.linear(x, n, &format!("{p}attention.self.query"));
        let k = self.linear(x, n, &format!("{p}attention.self.key"));
        let v = self.linear(x, n, &format!("{p}attention.self.value"));
        let mut ctx = vec![0f32; n * d];
        let scale = (1.0 / (head as f64).sqrt()) as f32;
        let mut att = vec![0f32; n];
        for h in 0..self.heads {
            let o = h * head;
            for i in 0..n {
                let mut top = f32::NEG_INFINITY;
                for j in 0..n {
                    let mut s = 0f32;
                    for c in 0..head {
                        s += q[i * d + o + c] * k[j * d + o + c];
                    }
                    att[j] = s * scale;
                    top = top.max(att[j]);
                }
                let mut sum = 0f32;
                for a in &mut att {
                    *a = f64::from(*a - top).exp() as f32;
                    sum += *a;
                }
                for j in 0..n {
                    let a = att[j] / sum;
                    for c in 0..head {
                        ctx[i * d + o + c] += a * v[j * d + o + c];
                    }
                }
            }
        }
        let mut a = self.linear(&ctx, n, &format!("{p}attention.output.dense"));
        a.iter_mut().zip(x).for_each(|(a, x)| *a += x);
        self.norm(&mut a, &format!("{p}attention.output.LayerNorm"));
        let mut f = self.linear(&a, n, &format!("{p}intermediate.dense"));
        for v in &mut f {
            let x = f64::from(*v);
            *v = (0.5 * x * (1.0 + erf(x / std::f64::consts::SQRT_2))) as f32;
        }
        let mut out = self.linear(&f, n, &format!("{p}output.dense"));
        out.iter_mut().zip(&a).for_each(|(o, a)| *o += a);
        self.norm(&mut out, &format!("{p}output.LayerNorm"));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(kind: &str, header: &str, vocab: &[&str], numbers: &[u8]) -> Vec<u8> {
        let header = format!(r#"{{"kind":"{kind}",{header}}}"#);
        let mut out = MAGIC.to_vec();
        out.extend((header.len() as u32).to_le_bytes());
        out.extend(header.as_bytes());
        for v in vocab {
            out.extend(v.as_bytes());
            out.push(b'\n');
        }
        out.extend(numbers);
        out
    }

    #[test]
    fn a_static_model_averages_its_tokens() {
        let vocab = ["[UNK]", "love", "joy", "bread"];
        let mut numbers: Vec<u8> = [1.0f32; 4].iter().flat_map(|s| s.to_le_bytes()).collect();
        let rows: [i8; 12] = [9, 9, 9, 10, 0, 0, 8, 6, 0, 0, 0, -20];
        numbers.extend(rows.map(|v| v as u8));
        let bytes = file("static", r#""dim":3,"rows":4,"vocab":4"#, &vocab, &numbers);
        let m = Static::read(&bytes[..]).unwrap();
        let embed = |t: &str| m.embed(t).unwrap();
        let (love, joy, bread) = (embed("love"), embed("joy"), embed("bread"));
        assert!(similarity(&love, &love) > 0.999);
        assert!(similarity(&love, &joy) > similarity(&love, &bread));
        // Unknown words are left out, and only unknown words make no fingerprint.
        assert_eq!(embed("love zzz"), love);
        assert!(m.embed("zzz").is_none());
        assert!(Static::read(&b"nope"[..]).is_err());
    }
}
