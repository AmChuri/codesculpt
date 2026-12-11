# Homebrew formula for the AmChuri/homebrew-codesculpt tap.
# Install: brew install AmChuri/codesculpt/codesculpt
# Installs the prebuilt release binaries (no Rust or Xcode tools needed). For a new release,
# update version and the four sha256 values from the release's *.tar.gz files.
class Codesculpt < Formula
  desc "Code-first 3D modelling for makers and LLM agents (CLI + MCP server)"
  homepage "https://github.com/AmChuri/codesculpt"
  version "0.5.0"
  license "GPL-3.0-or-later"

  on_macos do
    on_arm do
      url "https://github.com/AmChuri/codesculpt/releases/download/v0.5.0/codesculpt-macos-aarch64.tar.gz"
      sha256 "c2141b18fa9c2acc9e1ffaf3c270364f900cf16474b69df21643e749264bf3eb"
    end
    on_intel do
      url "https://github.com/AmChuri/codesculpt/releases/download/v0.5.0/codesculpt-macos-x86_64.tar.gz"
      sha256 "06e9139221adbeb397142f13b9ec1c76d45215f1e5d25559b3ed4e091cc914c2"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/AmChuri/codesculpt/releases/download/v0.5.0/codesculpt-linux-aarch64-musl.tar.gz"
      sha256 "d7de94136b8c8a14e1a37a591240e0a7667b3c98453e3bafb2c86db8f6d08a29"
    end
    on_intel do
      url "https://github.com/AmChuri/codesculpt/releases/download/v0.5.0/codesculpt-linux-x86_64-musl.tar.gz"
      sha256 "db734b214d773136bc592dd5192f66f4d795f96ac3d668e5b4550b8437659398"
    end
  end

  def install
    bin.install "codesculpt", "codesculpt-mcp"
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
