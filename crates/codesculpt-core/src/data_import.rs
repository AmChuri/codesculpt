//! Small data files a script can read for its numbers: CSV / TSV tables (`load_csv`) and JSON
//! (`load_json`). Files come through the scene's asset rules (attached assets, or the `--root`
//! folders on a native run); nothing here touches the file system or the network.

/// Largest data file a script may read (16 MiB).
pub const MAX_DATA_BYTES: usize = 16 << 20;
/// Most values (table cells, or JSON numbers, strings and booleans) one file may give a script.
pub const MAX_DATA_VALUES: usize = 250_000;

/// One value read from a data file.
#[derive(Debug, Clone, PartialEq)]
pub enum DataValue {
    Num(f64),
    Bool(bool),
    Str(String),
    List(Vec<DataValue>),
}

/// Rows of a CSV/TSV table. `sep` splits cells (`,` by default; `'\t'` for TSV); a cell in double
/// quotes may hold the separator and `""` for a quote. A cell that reads as a finite number is a
/// number, any other cell a string (trimmed). Blank lines and lines starting with `#` are skipped;
/// `header` drops the first row.
pub fn parse_csv(text: &str, sep: char, header: bool) -> Result<Vec<Vec<DataValue>>, String> {
    if sep == '"' || sep == '\n' || sep == '\r' {
        return Err(format!("load_csv: sep={sep:?} cannot split cells"));
    }
    let mut rows = Vec::new();
    let mut values = 0usize;
    let mut skipped_header = !header;
    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        if !skipped_header {
            skipped_header = true;
            continue;
        }
        let cells = split_csv_line(line, sep);
        values += cells.len();
        if values > MAX_DATA_VALUES {
            return Err(format!("load_csv: more than {MAX_DATA_VALUES} cells"));
        }
        rows.push(cells.into_iter().map(|c| cell_value(&c)).collect());
    }
    Ok(rows)
}

fn split_csv_line(line: &str, sep: char) -> Vec<(String, bool)> {
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' && cur.trim().is_empty() {
            cur.clear();
            in_quotes = true;
            quoted = true;
        } else if c == sep {
            cells.push((std::mem::take(&mut cur), quoted));
            quoted = false;
        } else {
            cur.push(c);
        }
    }
    cells.push((cur, quoted));
    cells
}

fn cell_value((text, quoted): &(String, bool)) -> DataValue {
    let t = if *quoted { text.as_str() } else { text.trim() };
    if !quoted {
        if let Ok(n) = t.parse::<f64>() {
            if n.is_finite() {
                return DataValue::Num(n);
            }
        }
    }
    DataValue::Str(t.to_string())
}

/// The JSON value at `key` (a dotted path such as `"enclosure.w"` or `"holes.0"`; `None` = the
/// whole file). Objects read as lists of `[key, value]` pairs sorted by key, `null` as 0.
pub fn parse_json(bytes: &[u8], key: Option<&str>) -> Result<DataValue, String> {
    let root: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| format!("load_json: invalid JSON: {e}"))?;
    let mut cur = &root;
    if let Some(path) = key {
        for seg in path.split('.').filter(|s| !s.is_empty()) {
            cur = match cur {
                serde_json::Value::Object(map) => map.get(seg).ok_or_else(|| {
                    let keys: Vec<&str> = map.keys().take(12).map(String::as_str).collect();
                    format!("load_json: key '{seg}' of '{path}' not found (keys here: {})", keys.join(", "))
                })?,
                serde_json::Value::Array(items) => {
                    let i: usize = seg.parse().map_err(|_| format!("load_json: '{seg}' of '{path}' must be a list index (0..{})", items.len()))?;
                    items.get(i).ok_or_else(|| format!("load_json: index {i} of '{path}' is past the end ({} items)", items.len()))?
                }
                _ => return Err(format!("load_json: '{seg}' of '{path}' goes into a value that is not an object or list")),
            };
        }
    }
    let mut budget = MAX_DATA_VALUES;
    json_value(cur, &mut budget)
}

fn json_value(v: &serde_json::Value, budget: &mut usize) -> Result<DataValue, String> {
    if *budget == 0 {
        return Err(format!("load_json: more than {MAX_DATA_VALUES} values"));
    }
    *budget -= 1;
    Ok(match v {
        serde_json::Value::Null => DataValue::Num(0.0),
        serde_json::Value::Bool(b) => DataValue::Bool(*b),
        serde_json::Value::Number(n) => {
            let f = n.as_f64().filter(|f| f.is_finite()).ok_or_else(|| format!("load_json: number {n} is out of range"))?;
            DataValue::Num(f)
        }
        serde_json::Value::String(s) => DataValue::Str(s.clone()),
        serde_json::Value::Array(items) => DataValue::List(items.iter().map(|i| json_value(i, budget)).collect::<Result<_, _>>()?),
        serde_json::Value::Object(map) => DataValue::List(
            map.iter()
                .map(|(k, val)| Ok(DataValue::List(vec![DataValue::Str(k.clone()), json_value(val, budget)?])))
                .collect::<Result<_, String>>()?,
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_cells_quotes_header_and_comments() {
        let rows = parse_csv("# sizes\nname,w,h\n\"plate, big\",10, 4\npost,2,\"8\"\n\n", ',', true).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0], vec![DataValue::Str("plate, big".into()), DataValue::Num(10.0), DataValue::Num(4.0)]);
        // a quoted number stays text
        assert_eq!(rows[1][2], DataValue::Str("8".into()));
        let tsv = parse_csv("1\t2\n3\t\"a\"\"b\"\n", '\t', false).unwrap();
        assert_eq!(tsv[1], vec![DataValue::Num(3.0), DataValue::Str("a\"b".into())]);
        assert!(parse_csv("a", '"', false).is_err());
    }

    #[test]
    fn json_paths_objects_and_errors() {
        let j = br#"{"box":{"w":20,"d":12},"holes":[[-6,0,0],[6,0,0]],"name":"lid","on":true,"x":null}"#;
        assert_eq!(parse_json(j, Some("box.w")).unwrap(), DataValue::Num(20.0));
        assert_eq!(parse_json(j, Some("holes.1.0")).unwrap(), DataValue::Num(6.0));
        assert_eq!(parse_json(j, Some("x")).unwrap(), DataValue::Num(0.0));
        let DataValue::List(pairs) = parse_json(j, Some("box")).unwrap() else { panic!() };
        assert_eq!(pairs[0], DataValue::List(vec![DataValue::Str("d".into()), DataValue::Num(12.0)]));
        let e = parse_json(j, Some("box.h")).unwrap_err();
        assert!(e.contains("key 'h'") && e.contains("keys here: d, w"), "{e}");
        assert!(parse_json(j, Some("holes.5")).unwrap_err().contains("past the end"));
        assert!(parse_json(b"{oops", None).unwrap_err().contains("invalid JSON"));
    }
}
