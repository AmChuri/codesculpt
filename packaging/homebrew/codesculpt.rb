# Homebrew formula for the AmChuri/homebrew-codesculpt tap.
# Install: brew install AmChuri/codesculpt/codesculpt
# Update for a new tag with scripts/update_formula.sh vX.Y.Z (fills url and sha256).
class Codesculpt < Formula
  desc "Code-first 3D modelling for makers and LLM agents (CLI + MCP server)"
  homepage "https://github.com/AmChuri/codesculpt"
  url "https://github.com/AmChuri/codesculpt/archive/refs/tags/v0.5.0.tar.gz"
  sha256 "15563a28702cc2d74786c2970dc5b33eabad2f90f8d167024da7937354eae6fc"
  license "GPL-3.0-or-later"
  head "https://github.com/AmChuri/codesculpt.git", branch: "main"

  depends_on "rust" => :build

  def install
    system "cargo", "install", *std_cargo_args(path: "crates/codesculpt-cli")
    system "cargo", "install", *std_cargo_args(path: "crates/codesculpt-mcp")
  end

  test do
    (testpath/"tag.sculpt").write <<~SCULPT
      units("mm")
      tag = plaque(60, 20, t=3, border=2)
      name = text3d("OK", height=8, depth=1) | move(0, 0, 2.99)
    SCULPT
    output = shell_output("#{bin}/codesculpt eval --strict --terse --scene --out #{testpath}/tag.stl #{testpath}/tag.sculpt")
    assert_match "OK", output
    assert_predicate testpath/"tag.stl", :exist?
  end
end
