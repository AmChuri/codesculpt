# Homebrew formula for the AmChuri/homebrew-codesculpt tap.
# Install: brew install AmChuri/codesculpt/codesculpt
# Installs the prebuilt release binaries (no Rust or Xcode tools needed). For a new release,
# update version and the four sha256 values from the release's *.tar.gz files.
class Codesculpt < Formula
  desc "Code-first 3D modelling for LLM agents and makers: model, view, render, print"
  homepage "https://github.com/AmChuri/codesculpt"
  version "0.8.0"
  license "GPL-3.0-or-later"

  on_macos do
    on_arm do
      url "https://github.com/AmChuri/codesculpt/releases/download/v0.8.0/codesculpt-macos-aarch64.tar.gz"
      sha256 "417001793b6840928268ba011788e84b2f7f7655767bbb55a3c9a34df9f480a9"
    end
    on_intel do
      url "https://github.com/AmChuri/codesculpt/releases/download/v0.8.0/codesculpt-macos-x86_64.tar.gz"
      sha256 "9eaf699c2b8d2b82da267343c3ce97201a52d97bcc0d7883f82f5db081e6a2eb"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/AmChuri/codesculpt/releases/download/v0.8.0/codesculpt-linux-aarch64-musl.tar.gz"
      sha256 "d9d750b9d5ebcb0085fecb40c22547dd69a87c7808fb0fae13915cb2beb30d13"
    end
    on_intel do
      url "https://github.com/AmChuri/codesculpt/releases/download/v0.8.0/codesculpt-linux-x86_64-musl.tar.gz"
      sha256 "554f30c35253998aad654984952a0320e9a9a25513f351d5f4afc1db7866f7d2"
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
