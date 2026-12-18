# Homebrew formula for the AmChuri/homebrew-codesculpt tap.
# Install: brew install AmChuri/codesculpt/codesculpt
# Installs the prebuilt release binaries (no Rust or Xcode tools needed). For a new release,
# update version and the four sha256 values from the release's *.tar.gz files.
class Codesculpt < Formula
  desc "Code-first 3D modelling for LLM agents and makers: model, view, render, print"
  homepage "https://github.com/AmChuri/codesculpt"
  version "0.7.0"
  license "GPL-3.0-or-later"

  on_macos do
    on_arm do
      url "https://github.com/AmChuri/codesculpt/releases/download/v0.7.0/codesculpt-macos-aarch64.tar.gz"
      sha256 "a3bb3c681d30a987c25403b42e6a623ec25a136649f2a893ea68e7509a16c30c"
    end
    on_intel do
      url "https://github.com/AmChuri/codesculpt/releases/download/v0.7.0/codesculpt-macos-x86_64.tar.gz"
      sha256 "6077592f754a58a9687f1f78494459d292673f36447fd7e6b674c794046aa622"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/AmChuri/codesculpt/releases/download/v0.7.0/codesculpt-linux-aarch64-musl.tar.gz"
      sha256 "a492563cb5b33666d42d39fa07ffba1c65792b8eb7b8abe6e38237a95ef7e41e"
    end
    on_intel do
      url "https://github.com/AmChuri/codesculpt/releases/download/v0.7.0/codesculpt-linux-x86_64-musl.tar.gz"
      sha256 "db61db686d27dff199a9adfc3285bd347647fc5149e07c74a4d2e2642a7bfeec"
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
