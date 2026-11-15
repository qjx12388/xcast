#!/usr/bin/env python3
"""Exercise per-user installer upgrades in an isolated profile."""
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]


def main():
    with tempfile.TemporaryDirectory(prefix="xcast-installer-") as tmp:
        root = Path(tmp)
        package = root / "package"
        package.mkdir()
        for name in ("install.sh", "cc.corrin.xcast.desktop"):
            shutil.copy(ROOT / "packaging/linux" / name, package / name)
        shutil.copy(ROOT / "packaging/macos/AppIcon.png", package / "AppIcon.png")
        notice = ROOT / "crates/xcast-core/data/CLDR-QUARTER-LICENSE.txt"
        shutil.copy(notice, package)
        (package / "xcast-launcher").write_bytes(b"new executable\n")
        home = root / 'profile $money %u \\literal "quote"'
        data = home / "custom data"
        binary = home / ".local/bin/xcast-launcher"
        binary.parent.mkdir(parents=True)
        binary.write_bytes(b"previous executable\n")
        binary.chmod(0o751)
        user_data = data / "xcast/user-data.sqlite"
        user_data.parent.mkdir(parents=True)
        user_data.write_bytes(b"user data")
        env = dict(os.environ, HOME=str(home), XDG_DATA_HOME=str(data))

        def install():
            return subprocess.run(["sh", str(package / "install.sh")], env=env,
                                  capture_output=True, text=True)

        icon = package / "AppIcon.png"
        icon.rename(package / "saved-icon.png")
        result = install()
        assert result.returncode != 0, "missing icon must fail"
        assert binary.read_bytes() == b"previous executable\n"
        assert stat.S_IMODE(binary.stat().st_mode) == 0o751
        (package / "saved-icon.png").rename(icon)

        (package / notice.name).rename(package / "saved-notice")
        assert install().returncode != 0, "missing Unicode notice must fail"
        assert binary.read_bytes() == b"previous executable\n"
        (package / "saved-notice").rename(package / notice.name)

        desktop_source = package / "cc.corrin.xcast.desktop"
        source = desktop_source.read_text()
        desktop_source.write_text(source.replace("Exec=xcast-launcher", "Exec=wrong"))
        assert install().returncode != 0, "invalid desktop entry must fail"
        assert binary.read_bytes() == b"previous executable\n"
        desktop_source.write_text(source)

        fake_bin = root / "commands"
        fake_bin.mkdir()
        fake_mv = fake_bin / "mv"
        fake_mv.write_text('#!/bin/sh\ncase "${3-}" in */.local/bin/xcast-launcher) exit 1;; esac\nexec /bin/mv "$@"\n')
        fake_mv.chmod(0o755)
        env["PATH"] = str(fake_bin) + os.pathsep + os.environ["PATH"]
        assert install().returncode != 0, "failed executable replacement must fail"
        assert binary.read_bytes() == b"previous executable\n"
        assert stat.S_IMODE(binary.stat().st_mode) == 0o751
        env["PATH"] = os.environ["PATH"]
        assert user_data.read_bytes() == b"user data"
        assert not list(home.rglob(".xcast-*.??????")), "staging files must be cleaned"

        # Replacing a symlink must not overwrite the file it points at.
        external = root / "external-launcher"
        external.write_bytes(b"external executable\n")
        binary.unlink()
        binary.symlink_to(external)
        result = install()
        assert result.returncode == 0, result.stderr
        assert not binary.is_symlink()
        assert binary.read_bytes() == b"new executable\n"
        assert stat.S_IMODE(binary.stat().st_mode) == 0o755
        assert external.read_bytes() == b"external executable\n"
        assert user_data.read_bytes() == b"user data"
        installed_desktop = data / "applications/cc.corrin.xcast.desktop"
        assert "Exec=/usr/bin/env " in installed_desktop.read_text()
        assert (data / "icons/hicolor/1024x1024/apps/cc.corrin.xcast.png").is_file()
        assert (data / "xcast/licenses/CLDR-QUARTER-LICENSE.txt").read_bytes() == notice.read_bytes()
        if sys.platform.startswith("linux"):
            shutil.copy("/bin/sleep", binary)
            shutil.copy("/bin/sleep", package / "xcast-launcher")
            running = subprocess.Popen([str(binary), "30"])
            try:
                result = install()
                assert result.returncode == 0, result.stderr
                assert running.poll() is None, "running launcher stopped during upgrade"
                subprocess.run([str(binary), "0"], check=True)
            finally:
                running.terminate()
                running.wait(timeout=5)
        print("PASS: failed upgrades preserve launcher/mode and data; successful upgrade replaces symlink safely")


if __name__ == "__main__":
    main()
