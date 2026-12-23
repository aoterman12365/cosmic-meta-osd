use crate::spec::{Node, UiSpec};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::{BTreeSet, HashMap};

pub const TEMPLATE_VERSION: u32 = 1;

#[derive(Clone, Debug, Default)]
pub struct DataStore {
    values: HashMap<String, Value>,
}

impl DataStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, name: impl Into<String>, value: Value) {
        self.values.insert(name.into(), value);
    }

    pub fn remove(&mut self, name: &str) {
        self.values.remove(name);
    }

    pub fn get(&self, name: &str) -> Option<&Value> {
        self.values.get(name)
    }

    pub fn clear(&mut self) {
        self.values.clear();
    }

    pub fn names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.values.keys().map(|s| s.as_str()).collect();
        names.sort();
        names
    }
}

#[derive(Clone, Debug, Deserialize)]
struct RawTemplate {
    #[serde(default = "default_version")]
    version: u32,
    #[serde(default)]
    surfaces: HashMap<String, Value>,
    #[serde(default)]
    dependencies: HashMap<String, Vec<String>>,
    #[serde(default)]
    settings: Option<Value>,
}

fn default_version() -> u32 {
    TEMPLATE_VERSION
}

#[derive(Clone, Debug, Default)]
pub struct SurfaceDecl {
    pub namespace: Option<String>,
    pub anchor_top: bool,
    pub anchor_bottom: bool,
    pub anchor_left: bool,
    pub anchor_right: bool,
    pub margin_top: f32,
    pub margin_right: f32,
    pub margin_bottom: f32,
    pub margin_left: f32,
    pub exclusive_zone: i32,
    pub layer: String,
    pub input: String,
}

#[derive(Clone, Debug)]
pub struct Template {
    pub version: u32,
    pub surfaces: HashMap<String, Value>,
    pub dependencies: HashMap<String, Vec<String>>,
    pub settings: Option<Value>,
}

impl Template {
    pub fn parse(text: &str) -> Result<Self, String> {
        let raw: RawTemplate = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if raw.version != TEMPLATE_VERSION {
            return Err(format!(
                "unsupported template version {} (expected {})",
                raw.version, TEMPLATE_VERSION
            ));
        }
        Ok(Self {
            version: raw.version,
            surfaces: raw.surfaces,
            dependencies: raw.dependencies,
            settings: raw.settings,
        })
    }

    pub fn has_surface(&self, name: &str) -> bool {
        self.surfaces.contains_key(name)
    }

    pub fn surface_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.surfaces.keys().map(|s| s.as_str()).collect();
        names.sort();
        names
    }

    pub fn hosted_surface_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .surfaces
            .iter()
            .filter(|(_, v)| v.get("surface").is_some())
            .map(|(k, _)| k.clone())
            .collect();
        names.sort();
        names
    }

    pub fn surface_decl(&self, surface: &str) -> Option<SurfaceDecl> {
        let meta = self.surfaces.get(surface)?.get("surface")?.as_object()?;
        let mut decl = SurfaceDecl {
            layer: "overlay".into(),
            input: "none".into(),
            ..SurfaceDecl::default()
        };
        if let Some(ns) = meta.get("namespace").and_then(|v| v.as_str()) {
            decl.namespace = Some(ns.to_string());
        }
        match meta.get("anchor") {
            Some(Value::String(s)) => {
                for part in s.split(['|', ',', ' ', '-']) {
                    apply_anchor(&mut decl, part);
                }
            }
            Some(Value::Array(arr)) => {
                for item in arr {
                    if let Some(part) = item.as_str() {
                        apply_anchor(&mut decl, part);
                    }
                }
            }
            _ => {}
        }
        if let Some(margin) = meta.get("margin").and_then(|v| v.as_object()) {
            decl.margin_top = margin.get("top").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            decl.margin_right = margin.get("right").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            decl.margin_bottom = margin.get("bottom").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            decl.margin_left = margin.get("left").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        }
        if let Some(z) = meta.get("exclusive_zone").and_then(|v| v.as_i64()) {
            decl.exclusive_zone = z as i32;
        }
        if let Some(layer) = meta.get("layer").and_then(|v| v.as_str()) {
            decl.layer = layer.to_string();
        }
        if let Some(input) = meta.get("input").and_then(|v| v.as_str()) {
            decl.input = input.to_string();
        }
        Some(decl)
    }

    pub fn surface_spec(&self, surface: &str, data: &DataStore) -> Result<Option<UiSpec>, String> {
        let Some(value) = self.surfaces.get(surface) else {
            return Ok(None);
        };
        let root = value.get("root").unwrap_or(value);
        let mut scopes: Vec<(String, Value)> = Vec::new();
        let nodes = instantiate_node(root, data, &mut scopes)?;
        let Some(node_value) = nodes.into_iter().next() else {
            return Ok(None);
        };
        let node: Node = serde_json::from_value(node_value)
            .map_err(|e| format!("surface {surface}: {e}"))?;
        Ok(Some(UiSpec {
            version: 1,
            root: node,
        }))
    }
}

fn apply_anchor(decl: &mut SurfaceDecl, part: &str) {
    match part.trim().to_ascii_lowercase().as_str() {
        "top" => decl.anchor_top = true,
        "bottom" => decl.anchor_bottom = true,
        "left" => decl.anchor_left = true,
        "right" => decl.anchor_right = true,
        _ => {}
    }
}

/// Compile a static template source into a flattened template:
/// `$ref` components are expanded and data dependencies are extracted.
pub fn compile_template(source: &Value) -> Result<Value, String> {
    let obj = source
        .as_object()
        .ok_or_else(|| "template source must be an object".to_string())?;
    let empty_components = Map::new();
    let components = obj
        .get("components")
        .and_then(|v| v.as_object())
        .unwrap_or(&empty_components);
    let surfaces = obj
        .get("surfaces")
        .and_then(|v| v.as_object())
        .ok_or_else(|| "template source missing surfaces object".to_string())?;
    let mut out_surfaces = Map::new();
    let mut deps = Map::new();
    for (name, value) in surfaces {
        let root = value.get("root").unwrap_or(value);
        let expanded = expand_refs(root, components, &mut Vec::new())?;
        let mut set = BTreeSet::new();
        collect_deps(&expanded, &mut set);
        if let Some(surface_meta) = value.get("surface") {
            let mut out = Map::new();
            out.insert("root".into(), expanded);
            out.insert("surface".into(), surface_meta.clone());
            out_surfaces.insert(name.clone(), Value::Object(out));
        } else {
            out_surfaces.insert(name.clone(), expanded);
        }
        deps.insert(
            name.clone(),
            Value::Array(set.into_iter().map(Value::String).collect()),
        );
    }
    let mut out = Map::new();
    out.insert("version".into(), serde_json::json!(TEMPLATE_VERSION));
    out.insert("surfaces".into(), Value::Object(out_surfaces));
    out.insert("dependencies".into(), Value::Object(deps));
    if let Some(settings) = obj.get("settings") {
        out.insert("settings".into(), settings.clone());
    }
    Ok(Value::Object(out))
}

fn expand_refs(
    value: &Value,
    components: &Map<String, Value>,
    stack: &mut Vec<String>,
) -> Result<Value, String> {
    match value {
        Value::Array(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for v in arr {
                out.push(expand_refs(v, components, stack)?);
            }
            Ok(Value::Array(out))
        }
        Value::Object(obj) => {
            if let Some(r) = obj.get("$ref").and_then(|v| v.as_str()) {
                if stack.iter().any(|s| s == r) {
                    return Err(format!("component cycle: {} -> {r}", stack.join(" -> ")));
                }
                let Some(comp) = components.get(r) else {
                    return Err(format!("unknown component: {r}"));
                };
                stack.push(r.to_string());
                let mut merged = match expand_refs(comp, components, stack)? {
                    Value::Object(o) => o,
                    other => {
                        stack.pop();
                        return Err(format!("component {r} must expand to an object, got {other}"));
                    }
                };
                stack.pop();
                for (k, v) in obj {
                    if k == "$ref" {
                        continue;
                    }
                    let expanded = expand_refs(v, components, stack)?;
                    merged.insert(k.clone(), expanded);
                }
                Ok(Value::Object(merged))
            } else {
                let mut out = Map::new();
                for (k, v) in obj {
                    out.insert(k.clone(), expand_refs(v, components, stack)?);
                }
                Ok(Value::Object(out))
            }
        }
        other => Ok(other.clone()),
    }
}

fn collect_deps(value: &Value, out: &mut BTreeSet<String>) {
    let mut locals = Vec::new();
    collect_deps_scoped(value, out, &mut locals);
}

fn collect_deps_scoped(value: &Value, out: &mut BTreeSet<String>, locals: &mut Vec<String>) {
    match value {
        Value::Object(obj) => {
            if let Some(path) = obj.get("$bind").and_then(|v| v.as_str()) {
                let root = path.split('.').next().unwrap_or("");
                if !root.is_empty() && !locals.iter().any(|l| l == root) {
                    out.insert(root.to_string());
                }
            }
            if let Some(rep) = obj.get("$repeat").and_then(|v| v.as_object()) {
                if let Some(src) = rep.get("source") {
                    collect_deps_scoped(src, out, locals);
                }
                let alias = rep
                    .get("as")
                    .and_then(|v| v.as_str())
                    .unwrap_or("item")
                    .to_string();
                locals.push(alias);
                for (k, v) in obj {
                    if k != "$repeat" {
                        collect_deps_scoped(v, out, locals);
                    }
                }
                locals.pop();
            } else {
                for v in obj.values() {
                    collect_deps_scoped(v, out, locals);
                }
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_deps_scoped(v, out, locals);
            }
        }
        _ => {}
    }
}

fn instantiate_node(
    value: &Value,
    data: &DataStore,
    scopes: &mut Vec<(String, Value)>,
) -> Result<Vec<Value>, String> {
    let Some(obj) = value.as_object() else {
        return Err("template node must be an object".to_string());
    };
    if let Some(repeat) = obj.get("$repeat") {
        let Some(rep) = repeat.as_object() else {
            return Err("$repeat must be an object".to_string());
        };
        let source = rep
            .get("source")
            .ok_or_else(|| "$repeat missing source".to_string())?;
        let as_name = rep
            .get("as")
            .and_then(|v| v.as_str())
            .unwrap_or("item")
            .to_string();
        let mut resolved_source = resolve_value(source, data, scopes)?;
        if let Some(limit) = rep.get("limit").and_then(|v| v.as_u64()) {
            if let Value::Array(items) = &mut resolved_source {
                items.truncate(limit as usize);
            }
        }
        let mut rest = obj.clone();
        rest.remove("$repeat");
        let rest = Value::Object(rest);
        let mut out = Vec::new();
        if let Value::Array(items) = resolved_source {
            for item in items {
                scopes.push((as_name.clone(), item));
                let mut nodes = instantiate_node(&rest, data, scopes)?;
                scopes.pop();
                out.append(&mut nodes);
            }
        }
        return Ok(out);
    }
    if let Some(cond) = obj.get("$if") {
        let value = resolve_value(cond, data, scopes)?;
        if !truthy(&value) {
            return Ok(Vec::new());
        }
        let mut rest = obj.clone();
        rest.remove("$if");
        return instantiate_node(&Value::Object(rest), data, scopes);
    }
    let mut out = Map::new();
    for (k, v) in obj {
        if k == "children" {
            if let Some(arr) = v.as_array() {
                let mut children = Vec::new();
                for child in arr {
                    let mut nodes = instantiate_node(child, data, scopes)?;
                    children.append(&mut nodes);
                }
                out.insert(k.clone(), Value::Array(children));
            } else {
                out.insert(k.clone(), resolve_value(v, data, scopes)?);
            }
        } else {
            out.insert(k.clone(), resolve_value(v, data, scopes)?);
        }
    }
    Ok(vec![Value::Object(out)])
}

fn resolve_value(value: &Value, data: &DataStore, scopes: &[(String, Value)]) -> Result<Value, String> {
    match value {
        Value::Object(obj) => {
            if let Some(path) = obj.get("$bind").and_then(|v| v.as_str()) {
                return Ok(lookup(path, data, scopes).cloned().unwrap_or(Value::Null));
            }
            if obj.contains_key("$if") && (obj.contains_key("then") || obj.contains_key("else")) {
                let cond = resolve_value(obj.get("$if").unwrap(), data, scopes)?;
                return if truthy(&cond) {
                    match obj.get("then") {
                        Some(v) => resolve_value(v, data, scopes),
                        None => Ok(Value::Null),
                    }
                } else {
                    match obj.get("else") {
                        Some(v) => resolve_value(v, data, scopes),
                        None => Ok(Value::Null),
                    }
                };
            }
            if let Some(v) = obj.get("$not") {
                let resolved = resolve_value(v, data, scopes)?;
                return Ok(Value::Bool(!truthy(&resolved)));
            }
            if let Some(v) = obj.get("$nonempty") {
                let resolved = resolve_value(v, data, scopes)?;
                return Ok(Value::Bool(truthy(&resolved)));
            }
            if let Some(spec) = obj.get("$overflow_count") {
                let n = overflow_count(spec, data, scopes)?;
                return Ok(Value::Number(n.into()));
            }
            if let Some(spec) = obj.get("$overflow_text") {
                let n = overflow_count(spec, data, scopes)?;
                return Ok(Value::String(format!("+{n}")));
            }
            if let Some(spec) = obj.get("$eq") {
                let so = spec.as_object().ok_or_else(|| "$eq must be an object".to_string())?;
                let a = resolve_value(so.get("a").unwrap_or(&Value::Null), data, scopes)?;
                let b = resolve_value(so.get("b").unwrap_or(&Value::Null), data, scopes)?;
                return Ok(Value::Bool(values_equal(&a, &b)));
            }
            if let Some(spec) = obj.get("$bits") {
                let resolved = resolve_value(spec, data, scopes)?;
                let mut mask = 0u64;
                if let Value::Array(items) = resolved {
                    for (i, item) in items.iter().enumerate().take(64) {
                        if truthy(item) {
                            mask |= 1u64 << i;
                        }
                    }
                }
                return Ok(Value::Number(mask.into()));
            }
            if let Some(spec) = obj.get("$first_upper") {
                let resolved = resolve_value(spec, data, scopes)?;
                let text = resolved.as_str().unwrap_or("");
                let mut chars = text.chars();
                let out = match chars.next() {
                    Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
                    None => String::new(),
                };
                return Ok(Value::String(out));
            }
            if let Some(spec) = obj.get("$format") {
                return format_value(spec, data, scopes);
            }
            if let Some(spec) = obj.get("$gradient") {
                return gradient_value(spec, data, scopes);
            }
            let mut out = Map::new();
            for (k, v) in obj {
                out.insert(k.clone(), resolve_value(v, data, scopes)?);
            }
            Ok(Value::Object(out))
        }
        Value::Array(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for v in arr {
                out.push(resolve_value(v, data, scopes)?);
            }
            Ok(Value::Array(out))
        }
        other => Ok(other.clone()),
    }
}

fn values_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        _ => a == b,
    }
}

fn format_value(
    spec: &Value,
    data: &DataStore,
    scopes: &[(String, Value)],
) -> Result<Value, String> {
    let obj = spec
        .as_object()
        .ok_or_else(|| "$format must be an object".to_string())?;
    let available = match obj.get("available") {
        Some(v) => truthy(&resolve_value(v, data, scopes)?),
        None => true,
    };
    let fallback = obj
        .get("fallback")
        .map(|v| resolve_value(v, data, scopes))
        .transpose()?
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .unwrap_or_else(|| "--".to_string());
    if !available {
        return Ok(Value::String(fallback));
    }
    let raw = resolve_value(obj.get("value").unwrap_or(&Value::Null), data, scopes)?;
    let number = match raw {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse::<f64>().ok(),
        _ => None,
    };
    let Some(number) = number else {
        return Ok(Value::String(fallback));
    };
    let prefix = obj
        .get("prefix")
        .map(|v| resolve_value(v, data, scopes))
        .transpose()?
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .unwrap_or_default();
    let suffix = obj
        .get("suffix")
        .map(|v| resolve_value(v, data, scopes))
        .transpose()?
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .unwrap_or_default();
    let decimals = obj
        .get("decimals")
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
        .min(6) as usize;
    Ok(Value::String(format!(
        "{prefix}{number:.decimals$}{suffix}"
    )))
}

fn parse_color_rgb(text: &str) -> Option<[f32; 3]> {
    let s = text.trim();
    if let Some(hex) = s.strip_prefix('#') {
        let parse = |range: std::ops::Range<usize>| u8::from_str_radix(hex.get(range)?, 16).ok();
        return match hex.len() {
            6 | 8 => Some([
                parse(0..2)? as f32 / 255.0,
                parse(2..4)? as f32 / 255.0,
                parse(4..6)? as f32 / 255.0,
            ]),
            3 | 4 => Some([
                parse(0..1)? as f32 / 15.0,
                parse(1..2)? as f32 / 15.0,
                parse(2..3)? as f32 / 15.0,
            ]),
            _ => None,
        };
    }
    let inner = s
        .strip_prefix("rgba(")
        .or_else(|| s.strip_prefix("rgb("))?
        .strip_suffix(')')?;
    let mut parts = inner.split(',').map(|p| p.trim());
    let r = parts.next()?.parse::<f32>().ok()? / 255.0;
    let g = parts.next()?.parse::<f32>().ok()? / 255.0;
    let b = parts.next()?.parse::<f32>().ok()? / 255.0;
    Some([r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0)])
}

fn css_rgb(c: [f32; 3]) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        (c[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (c[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (c[2].clamp(0.0, 1.0) * 255.0).round() as u8
    )
}

fn gradient_value(
    spec: &Value,
    data: &DataStore,
    scopes: &[(String, Value)],
) -> Result<Value, String> {
    let obj = spec
        .as_object()
        .ok_or_else(|| "$gradient must be an object".to_string())?;
    if let Some(enabled) = obj.get("enabled") {
        if !truthy(&resolve_value(enabled, data, scopes)?) {
            return Ok(Value::Null);
        }
    }
    let colors = resolve_value(
        obj.get("colors").unwrap_or(&Value::Null),
        data,
        scopes,
    )?;
    let Some(items) = colors.as_array() else {
        return Ok(Value::Null);
    };
    if items.len() < 2 {
        return Ok(Value::Null);
    }
    let Some(a) = items[0].as_str().and_then(parse_color_rgb) else {
        return Ok(Value::Null);
    };
    let Some(b) = items[1].as_str().and_then(parse_color_rgb) else {
        return Ok(Value::Null);
    };
    let base = obj
        .get("base")
        .map(|v| resolve_value(v, data, scopes))
        .transpose()?
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .and_then(|s| parse_color_rgb(&s))
        .unwrap_or([18.0 / 255.0, 19.0 / 255.0, 24.0 / 255.0]);
    let mix = obj
        .get("mix")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.42)
        .clamp(0.0, 1.0) as f32;
    let angle = obj.get("angle").and_then(|v| v.as_f64()).unwrap_or(135.0) as f32;
    let opacity = obj
        .get("opacity")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.92)
        .clamp(0.0, 1.0);
    let blend = |c: [f32; 3]| {
        [
            c[0] * (1.0 - mix) + base[0] * mix,
            c[1] * (1.0 - mix) + base[1] * mix,
            c[2] * (1.0 - mix) + base[2] * mix,
        ]
    };
    Ok(serde_json::json!({
        "angle": angle,
        "start": css_rgb(blend(a)),
        "end": css_rgb(blend(b)),
        "opacity": opacity,
    }))
}

fn overflow_count(
    spec: &Value,
    data: &DataStore,
    scopes: &[(String, Value)],
) -> Result<u64, String> {
    let obj = spec.as_object().ok_or_else(|| "$overflow spec must be an object".to_string())?;
    let source = obj
        .get("source")
        .ok_or_else(|| "$overflow missing source".to_string())?;
    let resolved = resolve_value(source, data, scopes)?;
    let limit = obj.get("limit").and_then(|v| v.as_u64()).unwrap_or(u64::MAX);
    let len = match resolved {
        Value::Array(a) => a.len() as u64,
        _ => 0,
    };
    Ok(len.saturating_sub(limit))
}

fn lookup<'a>(path: &str, data: &'a DataStore, scopes: &'a [(String, Value)]) -> Option<&'a Value> {
    let mut parts = path.split('.');
    let first = parts.next()?;
    let mut current: Option<&Value> = scopes
        .iter()
        .rev()
        .find(|(name, _)| name == first)
        .map(|(_, v)| v)
        .or_else(|| data.get(first));
    for part in parts {
        let v = current?;
        current = match v {
            Value::Object(obj) => obj.get(part),
            Value::Array(arr) => part.parse::<usize>().ok().and_then(|i| arr.get(i)),
            _ => None,
        };
    }
    current
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|x| x != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(_) => true,
    }
}
