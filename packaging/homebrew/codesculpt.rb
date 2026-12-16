# Homebrew formula for the AmChuri/homebrew-codesculpt tap.
# Install: brew install AmChuri/codesculpt/codesculpt
# Installs the prebuilt release binaries (no Rust or Xcode tools needed). For a new release,
# update version and the four sha256 values from the release's *.tar.gz files.
class Codesculpt < Formula
  desc "Code-first 3D modelling for LLM agents and makers: model, view, render, print"
  homepage "https://github.com/AmChuri/codesculpt"
  version "0.6.0"
  license "GPL-3.0-or-later"

  on_macos do
    on_arm do
      url "https://github.com/AmChuri/codesculpt/releases/download/v0.6.0/codesculpt-macos-aarch64.tar.gz"
      sha256 "94f10d5856426391883ff6a6d85e3078b3b7916e9f568b3aecc339e26bd29885"
    end
    on_intel do
      url "https://github.com/AmChuri/codesculpt/releases/download/v0.6.0/codesculpt-macos-x86_64.tar.gz"
      sha256 "b8143c588578b027437f1aab5875bd0ceec4b8930344dc6c5bf01ef2dd49812b"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/AmChuri/codesculpt/releases/download/v0.6.0/codesculpt-linux-aarch64-musl.tar.gz"
      sha256 "86d7147df6a4f904e6c8d09e25d9b4215b3bf753fa649adfba9dc0df02a3d36d"
    end
    on_intel do
      url "https://github.com/AmChuri/codesculpt/releases/download/v0.6.0/codesculpt-linux-x86_64-musl.tar.gz"
      sha256 "0459ad956e68474cf6b7fd61f9ffe414547f0a8c0afb1be42d7bda6bebb3038b"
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
