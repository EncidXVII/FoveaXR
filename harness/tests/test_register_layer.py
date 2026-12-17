# Copyright (C) 2026 EncidXVII
# SPDX-License-Identifier: GPL-3.0-or-later

"""installer/register-layer.ps1 on a throwaway registry key: other tools' layers survive, and nothing is left behind."""
import os
import subprocess
import tempfile
import unittest
import winreg

SCRIPT = os.path.join(os.path.dirname(__file__), "..", "..", "installer", "register-layer.ps1")
REAL = r"Software\Khronos\OpenXR\1\ApiLayers\Implicit"
ROOT = rf"Software\FoveaXR-test-{os.getpid()}"
KEY = ROOT + r"\ApiLayers\Implicit"
OTHER = r"C:\Other tool\layer.json"


def values():
    """The key's values by name, or None without the key."""
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, KEY) as k:
            return {n: v for n, v, _ in (winreg.EnumValue(k, i) for i in range(winreg.QueryInfoKey(k)[1]))}
    except FileNotFoundError:
        return None


class RegisterLayer(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.addCleanup(self.drop_key)
        self.manifest = os.path.join(os.path.realpath(tmp.name), "layer.json")
        self.script = os.path.join(tmp.name, "register-layer.ps1")
        with open(SCRIPT, encoding="utf-8") as f:
            text = f.read()
        # The script names the real key once; the copy that runs here must not know it.
        self.assertEqual(text.count(REAL), 1)
        with open(self.script, "w", encoding="utf-8") as f:
            f.write(text.replace(REAL, KEY))
        open(self.manifest, "w").close()

    def drop_key(self):
        for key in (KEY, os.path.dirname(KEY), ROOT):
            try:
                winreg.DeleteKey(winreg.HKEY_CURRENT_USER, key)
            except FileNotFoundError:
                pass

    def run_script(self, *more):
        subprocess.run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", self.script,
                        "-Manifest", self.manifest, *more], check=True, capture_output=True)

    def test_other_layers_survive(self):
        # Switched off by its user (1): the value has to come through as well as the name.
        with winreg.CreateKey(winreg.HKEY_CURRENT_USER, KEY) as k:
            winreg.SetValueEx(k, OTHER, 0, winreg.REG_DWORD, 1)
        for _ in range(2):  # An update registers again over the first time.
            self.run_script()
            self.assertEqual(values(), {OTHER: 1, self.manifest: 0})
        self.run_script("-Remove")
        self.assertEqual(values(), {OTHER: 1})

    def test_missing_key_is_created_and_removed(self):
        self.run_script()
        self.assertEqual(values(), {self.manifest: 0})
        self.run_script("-Remove")
        with self.assertRaises(FileNotFoundError):
            winreg.OpenKey(winreg.HKEY_CURRENT_USER, ROOT)


if __name__ == "__main__":
    unittest.main()
