//! MCP prompts and resources: workflow prompts a user can pick in the client, and the language
//! spec and its topics as readable resources. Neither adds to `tools/list`.
//!
//! Everything served here is text compiled into the binary: a resource URI names a spec topic,
//! never a file, so `resources/read` cannot reach the disk (stdio `--root` and the hosted server
//! stay as they are). The npm server (bin/codesculpt-mcp.mjs) serves the same prompts and URIs.

use codesculpt_lang::{spec_topic, SPEC_PIPE};
use serde_json::{json, Value};

/// JSON-RPC error code for an unknown resource (MCP).
pub(crate) const RESOURCE_NOT_FOUND: i64 = -32002;
/// JSON-RPC error code for bad params, such as an unknown prompt.
pub(crate) const INVALID_PARAMS: i64 = -32602;

const SPEC_URI: &str = "codesculpt://spec";

/// The spec topics served as `codesculpt://spec/<topic>` (the `inspect` topics, without the
/// `normals` alias of `uv`), with one line on what each holds.
pub(crate) const SPEC_RESOURCES: &[(&str, &str)] = &[
    ("maker", "Maker recipes: pots, trays, boxes with lids, joints and fits, text, SVG and picture input, print checks, Bambu files"),
    ("deform", "solidify and deform: bend, twist, taper, curve, lattice"),
    ("curves", "Curves and outlines: bezier, nurbs, extrude2d holes, outline, heightmap, trace, sweep"),
    ("sketch", "2D sketches: rect2d, circle2d, poly2d, 2D booleans, offset, fillet, then extrude2d/revolve/loft/sweep; smooth_add"),
    ("uv", "Normals, UV unwrap, decimate, vertex colours, photo textures"),
    ("remesh", "repair, remesh, bisect and load for imported meshes"),
    ("scene", "Groups, instances, pivots, camera, lights, world"),
    ("expect", "expect() requirements: size, fits, walls, holes, printable"),
    ("params", "param() values, --set and customizer pages"),
    ("anim", "animate(), t and frame, GIF and video output"),
];

/// One prompt: name, description, arguments `(name, description)`, and the message text with
/// `{arg}` placeholders (an argument left out uses its default, the third item).
struct Prompt {
    name: &'static str,
    description: &'static str,
    args: &'static [(&'static str, &'static str, &'static str)],
    text: &'static str,
}

const PROMPTS: &[Prompt] = &[
    Prompt {
        name: "print-part",
        description: "Model a part for 3D printing in millimetres, check it, and write the print files.",
        args: &[
            ("part", "What to make, e.g. a 60 mm pen holder", "the part"),
            ("printer", "Printer for the print check: a1, a1_mini, p1s, mk4s ... (default a1)", "a1"),
        ],
        text: r#"Make {part} for 3D printing with CodeSculpt. Start the code with units("mm") and build it standing on z=0. Write the requirements into the script with expect(): size=, min_wall=0.84, on_bed=true, fits= for parts that go together, and printable="{printer}" for the print check (where the server cannot run it, it reports SKIP). Run eval until it reports WT=ok NM=0 and EXPECT n/n ok, fixing what each EXPECT FAIL line names. inspect(topic="maker") lists the recipes, fits and print options. Finish with one eval whose out=[...] writes a .bambu.3mf and a .png preview, and look at the preview."#,
    },
    Prompt {
        name: "fit-parts",
        description: "Make parts that fit together (lid and box, peg and hole) with measured FDM clearances.",
        args: &[
            ("parts", "The parts, e.g. a lid for a 50 mm box", "the parts"),
            ("fit", "press, snug, slip or loose (default slip)", "slip"),
        ],
        text: r#"Make {parts} so they fit together after printing on an FDM printer. Use the recipes that build both halves with a measured clearance (lidbox, peg, dovetail, snap_hook, magnet; inspect(topic="maker")) or fit("{fit}"), the clearance per side in mm: press 0.10, snug 0.15, slip 0.25, loose 0.40. Check the fit with the parts assembled, before laying them out: expect(a, fits=b, clearance="{fit}"). Then lay each part flat on z=0 for printing (lay_flat(), arrange()), check them again, and export them together with scene=true."#,
    },
    Prompt {
        name: "review-model",
        description: "Look at the model from several sides and check it before the final export.",
        args: &[("part", "Part name (default: every part)", "every part")],
        text: r#"Review {part} before the final export. Run inspect(lint=true) for watertightness, thin walls and parts that touch or overlap. Then export(paths=["review.png"], view="quad", scene=true) and a second picture with view="iso", and look for wrong proportions, pieces floating in the air, missing holes or faces that point the wrong way. Fix what you find with eval and look again."#,
    },
];

/// `prompts/list` result.
pub(crate) fn prompts_list() -> Value {
    let prompts: Vec<Value> = PROMPTS
        .iter()
        .map(|p| {
            let args: Vec<Value> = p
                .args
                .iter()
                .map(|(name, description, _)| json!({ "name": name, "description": description, "required": false }))
                .collect();
            json!({ "name": p.name, "description": p.description, "arguments": args })
        })
        .collect();
    json!({ "prompts": prompts })
}

/// `prompts/get` result for `params` (`name`, optional `arguments` of strings).
pub(crate) fn prompt_get(params: &Value) -> Result<Value, String> {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let names: Vec<&str> = PROMPTS.iter().map(|p| p.name).collect();
    let Some(p) = PROMPTS.iter().find(|p| p.name == name) else {
        let shown: String = name.chars().take(64).collect();
        return Err(format!("unknown prompt '{shown}' (valid: {})", names.join(", ")));
    };
    let given = match params.get("arguments") {
        None | Some(Value::Null) => serde_json::Map::new(),
        Some(Value::Object(m)) => m.clone(),
        Some(_) => return Err("prompt arguments must be an object of strings".into()),
    };
    if let Some(k) = given.keys().find(|k| !p.args.iter().any(|(a, _, _)| a == k)) {
        let valid: Vec<&str> = p.args.iter().map(|(a, _, _)| *a).collect();
        return Err(format!("prompt '{}' has no argument '{k}' (valid: {})", p.name, valid.join(", ")));
    }
    let mut text = p.text.to_string();
    for (arg, _, default) in p.args {
        let value = match given.get(*arg) {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.trim()).filter(|s| !s.is_empty()),
            Some(_) => return Err(format!("prompt argument '{arg}' must be a string")),
        };
        text = text.replace(&format!("{{{arg}}}"), value.unwrap_or(default));
    }
    Ok(json!({
        "description": p.description,
        "messages": [{ "role": "user", "content": { "type": "text", "text": text } }]
    }))
}

/// `resources/list` result.
pub(crate) fn resources_list() -> Value {
    let mut items = vec![json!({
        "uri": SPEC_URI,
        "name": "CodeSculpt-Pipe spec",
        "description": "The language reference (the same text as the eval tool's description)",
        "mimeType": "text/plain"
    })];
    for (topic, description) in SPEC_RESOURCES {
        items.push(json!({
            "uri": format!("{SPEC_URI}/{topic}"),
            "name": format!("Spec topic: {topic}"),
            "description": description,
            "mimeType": "text/plain"
        }));
    }
    json!({ "resources": items })
}

/// `resources/read` result for `params.uri`: only the spec URIs above, nothing else.
pub(crate) fn resource_read(params: &Value) -> Result<Value, (i64, String)> {
    let Some(uri) = params.get("uri").and_then(Value::as_str) else {
        return Err((INVALID_PARAMS, "resources/read needs params.uri".into()));
    };
    let text = if uri == SPEC_URI {
        Some(SPEC_PIPE)
    } else {
        uri.strip_prefix("codesculpt://spec/")
            .filter(|t| SPEC_RESOURCES.iter().any(|(topic, _)| topic == t))
            .and_then(|t| spec_topic(t).ok())
    };
    let Some(text) = text else {
        let shown: String = uri.chars().take(80).collect();
        return Err((
            RESOURCE_NOT_FOUND,
            format!("unknown resource '{shown}': resources/list names the spec URIs ({SPEC_URI} and {SPEC_URI}/<topic>)"),
        ));
    };
    Ok(json!({ "contents": [{ "uri": uri, "mimeType": "text/plain", "text": text }] }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompts_fill_their_arguments_and_refuse_unknown_ones() {
        let list = prompts_list();
        let names: Vec<&str> = list["prompts"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["print-part", "fit-parts", "review-model"]);
        for p in PROMPTS {
            // every placeholder is an argument, and every argument is used
            for (arg, _, _) in p.args {
                assert!(p.text.contains(&format!("{{{arg}}}")), "{}: {arg} unused", p.name);
            }
            // with no arguments, the defaults fill every placeholder
            let got = prompt_get(&json!({ "name": p.name })).unwrap();
            let text = got["messages"][0]["content"]["text"].as_str().unwrap();
            for (arg, _, default) in p.args {
                assert!(!text.contains(&format!("{{{arg}}}")) && text.contains(default), "{text}");
            }
        }
        let got = prompt_get(&json!({ "name": "print-part", "arguments": { "part": " a 40 mm coaster ", "printer": "p1s" } })).unwrap();
        let text = got["messages"][0]["content"]["text"].as_str().unwrap();
        assert!(text.starts_with("Make a 40 mm coaster for 3D printing") && text.contains(r#"printable="p1s""#), "{text}");
        let got = prompt_get(&json!({ "name": "fit-parts", "arguments": { "parts": "", "fit": null } })).unwrap();
        let text = got["messages"][0]["content"]["text"].as_str().unwrap();
        assert!(text.starts_with("Make the parts so") && text.contains(r#"clearance="slip""#), "{text}");

        let err = prompt_get(&json!({ "name": "nope" })).unwrap_err();
        assert!(err.contains("print-part, fit-parts, review-model"), "{err}");
        let err = prompt_get(&json!({ "name": "print-part", "arguments": { "colour": "red" } })).unwrap_err();
        assert!(err.contains("no argument 'colour'") && err.contains("part, printer"), "{err}");
        assert!(prompt_get(&json!({ "name": "print-part", "arguments": { "part": 3 } })).is_err());
        assert!(prompt_get(&json!({ "name": "print-part", "arguments": "x" })).is_err());
    }

    /// bin/codesculpt-mcp.mjs serves the same prompts (names, arguments, text) and resources.
    #[test]
    fn npm_server_has_the_same_prompts_and_resources() {
        let js_path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../bin/codesculpt-mcp.mjs");
        let js = std::fs::read_to_string(js_path).expect("read bin/codesculpt-mcp.mjs");
        for p in PROMPTS {
            assert!(js.contains(&format!("name: \"{}\",", p.name)), "npm prompt {}", p.name);
            assert!(js.contains(&format!("description: \"{}\",", p.description)), "npm description of {}", p.name);
            assert!(js.contains(&format!("text: `{}`,", p.text)), "npm text of {} differs", p.name);
            for (arg, description, default) in p.args {
                assert!(js.contains(&format!("[\"{arg}\", \"{description}\", \"{default}\"]")), "npm {} argument {arg}", p.name);
            }
        }
        assert_eq!(js.matches("text: `").count(), PROMPTS.len(), "npm has another prompt");
        for (topic, description) in SPEC_RESOURCES {
            assert!(js.contains(&format!("[\"{topic}\", \"{description}\"],")), "npm resource {topic}");
        }
        let start = js.find("const SPEC_RESOURCES = [").expect("npm SPEC_RESOURCES");
        let end = start + js[start..].find("];").unwrap();
        assert_eq!(js[start..end].matches("\n  [").count(), SPEC_RESOURCES.len(), "npm has another resource");
        for line in [
            format!("const SPEC_URI = \"{SPEC_URI}\";"),
            format!("const RESOURCE_NOT_FOUND = {RESOURCE_NOT_FOUND};"),
            format!("const INVALID_PARAMS = {INVALID_PARAMS};"),
            "description: \"The language reference (the same text as the eval tool's description)\",".to_string(),
        ] {
            assert!(js.contains(&line), "npm lacks {line}");
        }
    }

    #[test]
    fn resources_are_the_spec_and_its_topics_only() {
        let list = resources_list();
        let uris: Vec<&str> = list["resources"].as_array().unwrap().iter().map(|r| r["uri"].as_str().unwrap()).collect();
        assert_eq!(uris.len(), 1 + SPEC_RESOURCES.len());
        for uri in &uris {
            let body = resource_read(&json!({ "uri": uri })).unwrap();
            assert_eq!(body["contents"][0]["uri"], *uri);
            assert!(!body["contents"][0]["text"].as_str().unwrap().is_empty());
        }
        assert_eq!(resource_read(&json!({ "uri": SPEC_URI })).unwrap()["contents"][0]["text"], SPEC_PIPE);
        // every inspect topic except the `normals` alias is a resource
        let schema = crate::tools_schema();
        let inspect = schema.as_array().unwrap().iter().find(|t| t["name"] == "inspect").unwrap();
        let topics: Vec<&str> = inspect["inputSchema"]["properties"]["topic"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t.as_str().unwrap())
            .filter(|t| *t != "normals")
            .collect();
        let served: Vec<&str> = SPEC_RESOURCES.iter().map(|(t, _)| *t).collect();
        assert_eq!(topics, served);

        // nothing but those: no files, no aliases, no tricks
        for uri in [
            "file:///etc/passwd",
            "codesculpt://spec/../../etc/passwd",
            "codesculpt://spec/normals",
            "codesculpt://spec/maker/",
            "codesculpt://spec/MAKER",
            "codesculpt://spec/",
            "codesculpt://specmaker",
            "/etc/passwd",
            "",
        ] {
            let (code, msg) = resource_read(&json!({ "uri": uri })).unwrap_err();
            assert_eq!(code, RESOURCE_NOT_FOUND, "{uri}");
            assert!(msg.contains("resources/list"), "{msg}");
        }
        assert_eq!(resource_read(&json!({})).unwrap_err().0, INVALID_PARAMS);
    }
}
