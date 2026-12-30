cask "lifemirror-desktop" do
  version "1.6.1"
  sha256 "e3c38130331e7a6c0824f099010fffc08673d35b49bdab1c699fa3cdfd970cce"

  url "https://github.com/PieApps/lifemirror-desktop/releases/download/v#{version}/lifemirror-desktop_#{version}_aarch64.dmg"
  name "LifeMirror Desktop"
  desc "Privacy-first, local-focused productivity reflection utility"
  homepage "https://github.com/PieApps/lifemirror-desktop"

  depends_on arch: :arm64

  livecheck do
    url :url
    strategy :github_latest
  end

  app "LifeMirror Desktop.app"

  postflight do
    system_command "/usr/bin/xattr",
                   args: ["-dr", "com.apple.quarantine", "#{appdir}/LifeMirror Desktop.app"],
                   sudo: false
  end

  zap trash: [
    "~/Library/Application Support/com.lifemirror.desktop",
    "~/Library/Caches/com.lifemirror.desktop",
    "~/Library/WebKit/com.lifemirror.desktop",
  ]
end

