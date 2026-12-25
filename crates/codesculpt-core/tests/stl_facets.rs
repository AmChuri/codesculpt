use codesculpt_core::import::read_stl_bytes;

#[test]
fn ascii_stl_does_not_join_vertices_across_facets() {
    let input = b"solid demo\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nendloop\nendfacet\nfacet normal 0 0 1\nouter loop\nvertex 0 1 0\nendloop\nendfacet\nendsolid demo";
    assert_eq!(
        read_stl_bytes(input).unwrap_err(),
        "ASCII STL facet must contain three vertices"
    );
}

#[test]
fn ascii_stl_ignores_triangles_with_repeated_vertices_like_binary_stl() {
    let input = b"solid demo\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 0 0 0\nvertex 1 0 0\nendloop\nendfacet\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid demo";
    assert_eq!(read_stl_bytes(input).unwrap().faces.len(), 1);
}

#[test]
fn ascii_stl_accepts_mixed_case_keywords_and_welds_shared_edges() {
    let input = b"solid tile\nFACET normal 0 0 1\nouter loop\nVertex 0 0 0\nvertex 1 0 0\nVERTEX 0 1 0\nendloop\nendfacet\nfacet normal 0 0 1\nouter loop\nvertex 1 0 0\nvertex 1 1 0\nvertex 0 1 0\nendloop\nENDFACET\nendsolid tile";
    let mesh = read_stl_bytes(input).unwrap();
    assert_eq!((mesh.faces.len(), mesh.verts.len()), (2, 4));
}

#[test]
fn ascii_stl_rejects_misplaced_or_incomplete_facets_even_after_a_valid_face() {
    let valid = "facet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\n";
    for tail in [
        "endfacet",
        "vertex 1 2 3",
        "facet normal 0 0 1\nfacet normal 0 0 1",
        "facet normal 0 0 1\nvertex 0 0 0\nendsolid tile",
        "facet normal 0 0 1\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0",
        "facet normal 0 0 1\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nvertex 1 1 1\nendfacet",
    ] {
        let input = format!("solid tile\n{valid}{tail}");
        let error = read_stl_bytes(input.as_bytes()).unwrap_err();
        assert!(error.contains("facet"), "{tail}: {error}");
    }
}

/// The byte-level ASCII fast path (spaces and tabs) and the exact `split_whitespace` grammar
/// (taken for other whitespace such as form feed) read the same file the same way, results
/// and errors alike (upstream #827).
#[test]
fn ascii_stl_fast_path_matches_the_split_whitespace_grammar() {
    let cube = [
        ([0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0]),
        ([0.0, 0.0, 0.0], [1.0, 1.0, 0.0], [1.0, 0.0, 0.0]),
        ([0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 1.0, 1.0]),
        ([0.0, 0.0, 1.0], [1.0, 1.0, 1.0], [0.0, 1.0, 1.0]),
        ([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0]),
        ([0.0, 0.0, 0.0], [1.0, 0.0, 1.0], [0.0, 0.0, 1.0]),
        ([0.0, 1.0, 0.0], [0.0, 1.0, 1.0], [1.0, 1.0, 1.0]),
        ([0.0, 1.0, 0.0], [1.0, 1.0, 1.0], [1.0, 1.0, 0.0]),
        ([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 1.0]),
        ([0.0, 0.0, 0.0], [0.0, 1.0, 1.0], [0.0, 1.0, 0.0]),
        ([1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [1.0, 1.0, 1.0]),
        ([1.0, 0.0, 0.0], [1.0, 1.0, 1.0], [1.0, 0.0, 1.0]),
    ];
    let render = |sep: &str, eol: &str, extra: &str| {
        let mut s = format!("solid{sep}cube{eol}");
        for (a, b, c) in cube {
            s += &format!("{sep}FACET{sep}normal 0 0 0{eol}{sep}outer{sep}loop{eol}");
            for p in [a, b, c] {
                s += &format!("{sep}\tVertex{sep}{}{sep}{}\t{}{sep}{eol}", p[0], p[1], p[2]);
            }
            s += &format!("{sep}endloop{eol}{sep}endfacet{eol}");
        }
        s += extra;
        s += &format!("endsolid{sep}cube{eol}");
        s
    };
    let fast = read_stl_bytes(render(" ", "\n", "").as_bytes()).unwrap();
    for (sep, eol) in [("\x0c", "\n"), (" ", "\r\n"), ("  ", "\n")] {
        let other = read_stl_bytes(render(sep, eol, "").as_bytes()).unwrap();
        assert_eq!(fast.verts, other.verts, "sep {sep:?} eol {eol:?}");
        let fv: Vec<_> = fast.faces.iter().map(|f| f.verts.to_vec()).collect();
        let ov: Vec<_> = other.faces.iter().map(|f| f.verts.to_vec()).collect();
        assert_eq!(fv, ov, "sep {sep:?} eol {eol:?}");
    }
    assert_eq!((fast.verts.len(), fast.faces.len()), (8, 12));

    for bad in [
        "facet normal 0 0 1\nouter loop\nvertex 0 x 0\n",
        "facet normal 0 0 1\nouter loop\nvertex 0 0\n",
        "facet normal 0 0 1\nouter loop\nvertex 0 0 inf\n",
        "vertex 0 0 0\n",
    ] {
        let a = read_stl_bytes(render(" ", "\n", bad).as_bytes()).unwrap_err();
        let b = read_stl_bytes(render("\x0c", "\n", &bad.replace(' ', "\x0c")).as_bytes()).unwrap_err();
        assert_eq!(a, b, "{bad:?}");
    }
}
