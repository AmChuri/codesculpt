/// Format an actionable error when a standalone expression produces a mesh or mesh list
/// that would otherwise be silently dropped.
pub(crate) fn discarded_expr_error(
    stmt_line: usize,
    pipe_head: Option<(&str, Option<&str>, bool)>,
    is_list: bool,
) -> String {
    if is_list {
        return format!(
            "line {stmt_line}: standalone mesh list expression would be discarded; assign it to a variable (e.g. 'items = ...') or combine it into a part (e.g. 'part = union([...])')"
        );
    }
    let fix = match pipe_head {
        Some((id, Some(op), extra_pipes)) => {
            let tail = if extra_pipes { " | ..." } else { "" };
            format!("prefix the statement with '{id} = ' (e.g. '{id} = {id} | {op}(...){tail}')")
        }
        Some((id, None, _)) => format!("prefix the statement with '{id} = '"),
        None => "assign it (e.g. 'name = ...')".to_string(),
    };
    format!(
        "line {stmt_line}: standalone mesh expression would be discarded because the scene already has parts; {fix}"
    )
}

/// Warning for `name = [mesh, ...]` (upstream #774, #777): the list is a variable, not a scene
/// part, so it is not exported. `part_kept` is true when an earlier part with that name stays in
/// the scene (reassigning a part's name to a non-mesh value never removes the part).
pub(crate) fn named_mesh_list_warning(stmt_line: usize, name: &str, part_kept: bool) -> String {
    let kept = if part_kept {
        format!("; the earlier part '{name}' is still in the scene and will be exported")
    } else {
        String::new()
    };
    format!(
        "line {stmt_line}: '{name}' is a list of meshes, not a scene part, so it is not exported{kept}; for one part write '{name} = union([...])' or '{name} = [...] | flat()', or rename it '_{name}' if it is a helper"
    )
}

/// Record consumed and overlapping refined operands against the newly committed destination part.
pub(crate) fn mark_provenance(
    scene: &mut codesculpt_core::Scene,
    dst: &str,
    consumed: Vec<String>,
    refined: Vec<String>,
) {
    for src_name in consumed {
        if src_name != dst {
            scene.mark_consumed_operand(&src_name);
        }
    }
    let dst_bb = scene.get_part(dst).ok().map(|p| p.aabb());
    for ref_name in refined {
        if ref_name != dst {
            if let (Some(dbb), Ok(src)) = (dst_bb, scene.get_part(&ref_name)) {
                if dbb.is_valid() && src.aabb().overlaps(&dbb, 0.0) {
                    scene.mark_consumed_operand(&ref_name);
                }
            }
        }
    }
}
