//! Skill installers (`npx skills add`, `mise skills add`) look for `skills/<name>/SKILL.md` and copy
//! that folder only; with `SKILL.md` alone at the root they took the whole repository (upstream
//! sculta #790). The root `SKILL.md` stays the source (npm package, sandbox kit, recipe tests), and
//! `skills/codesculpt/SKILL.md` must be an exact copy of it.

use std::path::Path;

#[test]
fn skills_folder_holds_an_exact_copy_of_the_root_skill() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let main = std::fs::read(root.join("SKILL.md")).expect("root SKILL.md");
    let copy = std::fs::read(root.join("skills/codesculpt/SKILL.md")).expect("skills/codesculpt/SKILL.md");
    assert!(
        main == copy,
        "skills/codesculpt/SKILL.md differs from SKILL.md: run `cp SKILL.md skills/codesculpt/SKILL.md`"
    );
    let folder = std::fs::read_dir(root.join("skills/codesculpt")).expect("skills/codesculpt").count();
    assert_eq!(folder, 1, "skills/codesculpt/ should hold SKILL.md only, so installers fetch one file");
    assert!(String::from_utf8_lossy(&copy).starts_with("---\nname: codesculpt\n"), "the folder name matches the skill name");
}
