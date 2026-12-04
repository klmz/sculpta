//! Tree-walking interpreter. Produces a `Program`: named parts (shapes), bones, references, poses
//! and settings. Meshing happens later in `scene`.

use super::builtins;
use super::parser::{Arg, Expr, Stmt, StmtKind};
use crate::field::NodeRef;
use crate::math::*;
use crate::rig::Bone;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Debug)]
pub struct Material {
    pub name: String,
    pub color: V3,
    pub metallic: f64,
    pub roughness: f64,
}

/// A mesh-space brush applied after meshing (things that are not pure field operations).
#[derive(Clone, Debug)]
pub struct MeshStroke {
    pub at: V3,
    pub r: f64,
    pub amt: f64,
    pub iters: usize,
}

#[derive(Clone, Debug)]
pub struct Shape {
    pub node: NodeRef,
    pub bones: Vec<Bone>,
    pub mat: Option<Material>,
    pub voxel: Option<f64>,
    pub smooth: Option<usize>,
    pub tris: Option<usize>,
    pub mesh_strokes: Vec<MeshStroke>,
    pub attach: Option<String>,
}

impl Shape {
    pub fn of(node: NodeRef) -> Shape {
        Shape {
            node,
            bones: vec![],
            mat: None,
            voxel: None,
            smooth: None,
            tris: None,
            mesh_strokes: vec![],
            attach: None,
        }
    }
    pub fn with_node(&self, node: NodeRef) -> Shape {
        let mut s = self.clone();
        s.node = node;
        s
    }
}

pub type Builtin = fn(&mut Interp, Vec<Val>, Vec<(String, Val)>) -> Result<Val, String>;

#[derive(Clone)]
pub enum Val {
    None,
    Num(f64),
    Bool(bool),
    Str(Rc<str>),
    List(Rc<Vec<Val>>),
    Shape(Rc<Shape>),
    Func(Rc<UserFn>),
    Builtin(&'static str, Builtin),
}

pub struct UserFn {
    pub name: String,
    pub params: Vec<(String, Option<Expr>)>,
    pub body: Expr,
}

impl std::fmt::Debug for Val {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.type_name())
    }
}

impl Val {
    pub fn type_name(&self) -> &'static str {
        match self {
            Val::None => "nothing",
            Val::Num(_) => "number",
            Val::Bool(_) => "bool",
            Val::Str(_) => "string",
            Val::List(_) => "list",
            Val::Shape(_) => "shape",
            Val::Func(_) | Val::Builtin(..) => "function",
        }
    }
    pub fn num(&self) -> Result<f64, String> {
        match self {
            Val::Num(v) => Ok(*v),
            Val::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
            o => Err(format!("expected a number, got a {}", o.type_name())),
        }
    }
    pub fn truthy(&self) -> bool {
        match self {
            Val::None => false,
            Val::Num(v) => *v != 0.0,
            Val::Bool(b) => *b,
            Val::Str(s) => !s.is_empty(),
            Val::List(l) => !l.is_empty(),
            _ => true,
        }
    }
    pub fn str(&self) -> Result<Rc<str>, String> {
        match self {
            Val::Str(s) => Ok(s.clone()),
            o => Err(format!("expected a string, got a {}", o.type_name())),
        }
    }
    pub fn list(&self) -> Result<Rc<Vec<Val>>, String> {
        match self {
            Val::List(l) => Ok(l.clone()),
            o => Err(format!("expected a list, got a {}", o.type_name())),
        }
    }
    pub fn vec3(&self) -> Result<V3, String> {
        match self {
            Val::List(l) if l.len() >= 3 => Ok(v3(l[0].num()?, l[1].num()?, l[2].num()?)),
            Val::List(l) if l.len() == 2 => Ok(v3(l[0].num()?, l[1].num()?, 0.0)),
            Val::Num(v) => Ok(V3::splat(*v)),
            o => Err(format!(
                "expected a point (x, y, z), got a {}",
                o.type_name()
            )),
        }
    }
    pub fn shape(&self) -> Result<Rc<Shape>, String> {
        match self {
            Val::Shape(s) => Ok(s.clone()),
            o => Err(format!("expected a shape, got a {}", o.type_name())),
        }
    }
    pub fn from_v3(p: V3) -> Val {
        Val::List(Rc::new(vec![Val::Num(p.x), Val::Num(p.y), Val::Num(p.z)]))
    }
}

pub struct RefDecl {
    pub view: String,
    pub file: String,
    pub height: f64,
    pub center: f64,
    pub ground: f64,
    pub opacity: f64,
}

pub struct PoseDecl {
    pub name: String,
    /// bone name -> euler rotation in degrees (in the bone's parent frame)
    pub rots: Vec<(String, V3)>,
}

#[derive(Default)]
pub struct Program {
    pub parts: Vec<(String, Rc<Shape>)>,
    pub bones: Vec<Bone>,
    pub references: Vec<RefDecl>,
    pub poses: Vec<PoseDecl>,
    pub unit: Option<String>,
    pub voxel: Option<f64>,
}

pub struct Interp {
    pub globals: HashMap<String, Val>,
    frames: Vec<HashMap<String, Val>>,
    pub prog: Program,
    pub steps: u64,
    pub max_steps: u64,
    depth: usize,
    /// shapes used to build other shapes are ingredients, not parts
    consumed: std::collections::HashSet<usize>,
}

const MAX_DEPTH: usize = 200;

impl Interp {
    pub fn new() -> Interp {
        let mut globals = HashMap::new();
        globals.insert("pi".into(), Val::Num(std::f64::consts::PI));
        globals.insert("tau".into(), Val::Num(std::f64::consts::TAU));
        for a in ["x", "y", "z"] {
            globals.insert(a.into(), Val::Str(a.into()));
        }
        for (name, f) in builtins::table() {
            globals.insert(name.to_string(), Val::Builtin(name, f));
        }
        Interp {
            globals,
            frames: Vec::new(),
            prog: Program::default(),
            steps: 0,
            max_steps: 5_000_000,
            depth: 0,
            consumed: Default::default(),
        }
    }

    fn lookup(&self, name: &str) -> Option<Val> {
        for f in self.frames.iter().rev() {
            if let Some(v) = f.get(name) {
                return Some(v.clone());
            }
        }
        self.globals.get(name).cloned()
    }

    pub fn run(&mut self, stmts: &[Stmt]) -> Result<(), String> {
        for s in stmts {
            self.stmt(s).map_err(|e| {
                if e.starts_with("line ") {
                    e
                } else {
                    format!("line {}: {}", s.line, e)
                }
            })?;
        }
        let consumed = &self.consumed;
        self.prog
            .parts
            .retain(|(_, sh)| !consumed.contains(&node_id(sh)));
        Ok(())
    }

    fn stmt(&mut self, s: &Stmt) -> Result<(), String> {
        match &s.kind {
            StmtKind::Assign(name, e) => {
                let v = self.eval(e)?;
                if let Val::Shape(sh) = &v {
                    if !name.starts_with('_') {
                        if let Some(slot) = self.prog.parts.iter_mut().find(|(n, _)| n == name) {
                            slot.1 = sh.clone();
                        } else {
                            self.prog.parts.push((name.clone(), sh.clone()));
                        }
                    }
                } else {
                    self.prog.parts.retain(|(n, _)| n != name);
                }
                self.globals.insert(name.clone(), v);
            }
            StmtKind::Def(name, params, body) => {
                let f = UserFn {
                    name: name.clone(),
                    params: params.clone(),
                    body: body.clone(),
                };
                self.globals.insert(name.clone(), Val::Func(Rc::new(f)));
            }
            StmtKind::Expr(e) => {
                self.eval(e)?;
            }
        }
        Ok(())
    }

    fn tick(&mut self) -> Result<(), String> {
        self.steps += 1;
        if self.steps > self.max_steps {
            return Err("script is too expensive (step limit reached)".into());
        }
        Ok(())
    }

    pub fn eval(&mut self, e: &Expr) -> Result<Val, String> {
        self.tick()?;
        match e {
            Expr::Num(v) => Ok(Val::Num(*v)),
            Expr::Str(s) => Ok(Val::Str(s.as_str().into())),
            Expr::Bool(b) => Ok(Val::Bool(*b)),
            Expr::Ident(n) => self.lookup(n).ok_or_else(|| format!("unknown name '{n}'")),
            Expr::List(items) => {
                let mut v = Vec::with_capacity(items.len());
                for it in items {
                    v.push(self.eval(it)?);
                }
                Ok(Val::List(Rc::new(v)))
            }
            Expr::Comp {
                expr,
                var,
                iter,
                cond,
            } => {
                let it = self.eval(iter)?.list()?;
                let mut out = Vec::with_capacity(it.len());
                self.frames.push(HashMap::new());
                let res = (|| {
                    for item in it.iter() {
                        self.frames
                            .last_mut()
                            .unwrap()
                            .insert(var.clone(), item.clone());
                        if let Some(c) = cond {
                            if !self.eval(c)?.truthy() {
                                continue;
                            }
                        }
                        out.push(self.eval(expr)?);
                    }
                    Ok::<(), String>(())
                })();
                self.frames.pop();
                res?;
                Ok(Val::List(Rc::new(out)))
            }
            Expr::Call { f, args } => {
                let fv = self.eval(f)?;
                let (pos, named) = self.eval_args(args)?;
                self.call(&fv, pos, named)
            }
            Expr::Pipe { lhs, f, args } => {
                let l = self.eval(lhs)?;
                let fv = self.eval(f)?;
                let (mut pos, named) = self.eval_args(args)?;
                pos.insert(0, l);
                self.call(&fv, pos, named)
            }
            Expr::Index(a, i) => {
                let l = self.eval(a)?.list()?;
                let i = self.eval(i)?.num()? as i64;
                let n = l.len() as i64;
                let k = if i < 0 { n + i } else { i };
                if k < 0 || k >= n {
                    return Err(format!("index {i} is out of range (length {n})"));
                }
                Ok(l[k as usize].clone())
            }
            Expr::Neg(a) => {
                let v = self.eval(a)?;
                arith("*", &v, &Val::Num(-1.0))
            }
            Expr::Not(a) => Ok(Val::Bool(!self.eval(a)?.truthy())),
            Expr::If(c, a, b) => {
                if self.eval(c)?.truthy() {
                    self.eval(a)
                } else {
                    self.eval(b)
                }
            }
            Expr::Bin(op, a, b) => {
                if *op == "and" {
                    let l = self.eval(a)?;
                    return if l.truthy() { self.eval(b) } else { Ok(l) };
                }
                if *op == "or" {
                    let l = self.eval(a)?;
                    return if l.truthy() { Ok(l) } else { self.eval(b) };
                }
                let l = self.eval(a)?;
                let r = self.eval(b)?;
                arith(op, &l, &r)
            }
        }
    }

    fn eval_args(&mut self, args: &[Arg]) -> Result<(Vec<Val>, Vec<(String, Val)>), String> {
        let mut pos = Vec::new();
        let mut named = Vec::new();
        for a in args {
            let v = self.eval(&a.val)?;
            match &a.name {
                Some(n) => named.push((n.clone(), v)),
                None => pos.push(v),
            }
        }
        Ok((pos, named))
    }

    pub fn call(
        &mut self,
        f: &Val,
        pos: Vec<Val>,
        named: Vec<(String, Val)>,
    ) -> Result<Val, String> {
        match f {
            Val::Builtin(name, b) => {
                let mut inputs = Vec::new();
                for v in pos.iter().chain(named.iter().map(|(_, v)| v)) {
                    collect_ids(v, &mut inputs);
                }
                let r = b(self, pos, named).map_err(|e| format!("{name}(): {e}"))?;
                if let Val::Shape(out) = &r {
                    let oid = node_id(out);
                    for id in inputs {
                        if id != oid {
                            self.consumed.insert(id);
                        }
                    }
                }
                Ok(r)
            }
            Val::Func(u) => {
                self.depth += 1;
                if self.depth > MAX_DEPTH {
                    self.depth -= 1;
                    return Err("functions nest too deeply".into());
                }
                let mut frame = HashMap::new();
                let mut it = pos.into_iter();
                for (p, d) in &u.params {
                    if let Some(v) = named.iter().find(|(n, _)| n == p).map(|(_, v)| v.clone()) {
                        frame.insert(p.clone(), v);
                    } else if let Some(v) = it.next() {
                        frame.insert(p.clone(), v);
                    } else if let Some(d) = d {
                        let v = self.eval(d)?;
                        frame.insert(p.clone(), v);
                    } else {
                        self.depth -= 1;
                        return Err(format!("{}(): missing argument '{}'", u.name, p));
                    }
                }
                for (n, _) in &named {
                    if !u.params.iter().any(|(p, _)| p == n) {
                        self.depth -= 1;
                        return Err(format!("{}(): unknown argument '{}'", u.name, n));
                    }
                }
                self.frames.push(frame);
                let r = self.eval(&u.body);
                self.frames.pop();
                self.depth -= 1;
                r
            }
            o => Err(format!("a {} is not a function", o.type_name())),
        }
    }
}

impl Default for Interp {
    fn default() -> Self {
        Interp::new()
    }
}

fn node_id(s: &Shape) -> usize {
    Rc::as_ptr(&s.node) as *const () as usize
}

fn collect_ids(v: &Val, out: &mut Vec<usize>) {
    match v {
        Val::Shape(s) => out.push(node_id(s)),
        Val::List(l) => l.iter().for_each(|x| collect_ids(x, out)),
        _ => {}
    }
}

/// Arithmetic on numbers, element-wise on lists (vectors), list concatenation with +.
pub fn arith(op: &str, a: &Val, b: &Val) -> Result<Val, String> {
    use Val::*;
    match (a, b) {
        (Num(x), Num(y)) => num_op(op, *x, *y),
        (Bool(_), _) | (_, Bool(_)) if matches!(op, "==" | "!=") => {
            let eq = a.truthy() == b.truthy();
            Ok(Bool(if op == "==" { eq } else { !eq }))
        }
        (Str(x), Str(y)) => match op {
            "+" => Ok(Str(format!("{x}{y}").into())),
            "==" => Ok(Bool(x == y)),
            "!=" => Ok(Bool(x != y)),
            _ => Err(format!("cannot use '{op}' on strings")),
        },
        (List(x), List(y)) => {
            if op == "+"
                && (x.is_empty()
                    || y.is_empty()
                    || x.len() != y.len()
                    || !x.iter().all(|v| matches!(v, Num(_))))
            {
                // concatenation for non-vector lists
                let mut v = (**x).clone();
                v.extend(y.iter().cloned());
                return Ok(List(Rc::new(v)));
            }
            if x.len() != y.len() {
                return Err(format!("vector sizes differ ({} vs {})", x.len(), y.len()));
            }
            let mut v = Vec::with_capacity(x.len());
            for (p, q) in x.iter().zip(y.iter()) {
                v.push(arith(op, p, q)?);
            }
            Ok(List(Rc::new(v)))
        }
        (List(x), Num(_)) => Ok(List(Rc::new(
            x.iter()
                .map(|p| arith(op, p, b))
                .collect::<Result<_, _>>()?,
        ))),
        (Num(_), List(y)) => Ok(List(Rc::new(
            y.iter()
                .map(|q| arith(op, a, q))
                .collect::<Result<_, _>>()?,
        ))),
        _ => Err(format!(
            "cannot use '{op}' on a {} and a {}",
            a.type_name(),
            b.type_name()
        )),
    }
}

fn num_op(op: &str, x: f64, y: f64) -> Result<Val, String> {
    Ok(match op {
        "+" => Val::Num(x + y),
        "-" => Val::Num(x - y),
        "*" => Val::Num(x * y),
        "/" => {
            if y == 0.0 {
                return Err("division by zero".into());
            }
            Val::Num(x / y)
        }
        "%" => Val::Num(x.rem_euclid(y)),
        "^" => Val::Num(x.powf(y)),
        "<" => Val::Bool(x < y),
        ">" => Val::Bool(x > y),
        "<=" => Val::Bool(x <= y),
        ">=" => Val::Bool(x >= y),
        "==" => Val::Bool(x == y),
        "!=" => Val::Bool(x != y),
        _ => return Err(format!("unknown operator '{op}'")),
    })
}
