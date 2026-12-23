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
}

fn default_version() -> u32 {
    TEMPLATE_VERSION
}

#[derive(Clone, Debug)]
pub struct Template {
    pub version: u32,
    pub surfaces: HashMap<String, Value>,
    pub dependencies: HashMap<String, Vec<String>>,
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

    pub fn surface_spec(&self, surface: &str, data: &DataStore) -> Result<Option<UiSpec>, String> {
        let Some(value) = self.surfaces.get(surface) else {
            return Ok(None);
        };
        let mut scopes: Vec<(String, Value)> = Vec::new();
        let nodes = instantiate_node(value, data, &mut scopes)?;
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
        let expanded = expand_refs(value, components, &mut Vec::new())?;
        let mut set = BTreeSet::new();
        collect_deps(&expanded, &mut set);
        out_surfaces.insert(name.clone(), expanded);
        deps.insert(
            name.clone(),
            Value::Array(set.into_iter().map(Value::String).collect()),
        );
    }
    Ok(serde_json::json!({
        "version": TEMPLATE_VERSION,
        "surfaces": Value::Object(out_surfaces),
        "dependencies": Value::Object(deps),
    }))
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
        let resolved_source = resolve_value(source, data, scopes)?;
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
