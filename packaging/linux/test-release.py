"""Exercise local release validation without Docker, GitHub access or uploads."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        for filename in ('scripts/release-linux.sh', 'packaging/linux/release-notes.md'):
            target = self.root / filename
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / filename, target)
        (self.root / 'Cargo.toml').write_text('[workspace.package]\nversion = "0.1.9-linux.1"\n')
        (self.root / '.gitignore').write_text('/dist\n/bin\n')
        self.git('init', '-q')
        self.git('add', '.')
        self.git('-c', 'user.name=Test', '-c', 'user.email=test@example.invalid',
                 '-c', 'commit.gpgsign=false', 'commit', '-qm', 'fixture')
        self.commit = self.git('rev-parse', 'HEAD').strip()
        self.git('tag', 'v0.1.9-linux.1')
        self.artifact = self.root / 'dist/Destruct-O-Vision-0.1.9-linux.1-x86_64.AppImage'
        self.artifact.parent.mkdir()
        self.artifact.write_bytes(b'test artifact')
        self.digest = hashlib.sha256(self.artifact.read_bytes()).hexdigest()
        self.metadata = dict(version='0.1.9-linux.1', commit=self.commit, dirty=False,
                             smoke_test_passed=True, arch='x86_64',
                             artifact=self.artifact.name, sha256=self.digest)
        self.write_metadata()
        Path(str(self.artifact) + '.sha256').write_text(f'{self.digest}  {self.artifact.name}\n')
        notes = (self.root / 'packaging/linux/release-notes.md').read_text()
        for key, value in dict(VERSION='0.1.9-linux.1', UPSTREAM_VERSION='0.1.9', COMMIT=self.commit, REPO='hacklab01/destruct-o-vision').items():
            notes = notes.replace(f'@{key}@', value)
        Path(str(self.artifact) + '.notes.md').write_text(notes)
        (self.root / 'bin').mkdir()
        gh = self.root / 'bin/gh'
        gh.write_text('#!/bin/sh\nif [ "$1" = api ]; then printf "%s\\n" "$REMOTE_COMMIT"; '
                      'else printf "%s\\n" "$@" > "$GH_CALLS"; fi\n')
        gh.chmod(0o755)
        self.env = dict(os.environ, PATH=f'{self.root}/bin:{os.environ["PATH"]}',
                        REMOTE_COMMIT=self.commit, GH_CALLS=str(self.root / 'dist/gh-calls'))

    def git(self, *args):
        return subprocess.check_output(['git', *args], cwd=self.root, text=True)

    def write_metadata(self):
        Path(str(self.artifact) + '.build.json').write_text(json.dumps(self.metadata))

    def run_release(self, *args, success):
        result = subprocess.run(['bash', 'scripts/release-linux.sh', *args],
                                cwd=self.root, env=self.env, text=True, capture_output=True)
        self.assertEqual(result.returncode == 0, success, result.stdout + result.stderr)
        return result

    def test_check_is_offline_and_validates(self):
        self.run_release('--check', 'v0.1.9-linux.1', success=True)
        self.assertFalse(Path(self.env['GH_CALLS']).exists())

    def test_rejects_modified_artifact(self):
        self.artifact.write_bytes(b'changed')
        self.run_release('--check', 'v0.1.9-linux.1', success=False)

    def test_rejects_dirty_build(self):
        self.metadata['dirty'] = True
        self.write_metadata()
        self.run_release('--check', 'v0.1.9-linux.1', success=False)

    def test_rejects_dirty_checkout(self):
        (self.root / 'uncommitted').write_text('change')
        self.run_release('--check', 'v0.1.9-linux.1', success=False)

    def test_requires_smoke_test(self):
        self.metadata.pop('smoke_test_passed')
        self.write_metadata()
        self.run_release('--check', 'v0.1.9-linux.1', success=False)

    def test_rejects_different_source(self):
        self.metadata['commit'] = '0' * 40
        self.write_metadata()
        self.run_release('--check', 'v0.1.9-linux.1', success=False)

    def test_rejects_different_remote_tag(self):
        self.env['REMOTE_COMMIT'] = '0' * 40
        self.run_release('v0.1.9-linux.1', success=False)
        self.assertFalse(Path(self.env['GH_CALLS']).exists())

    def test_creates_draft_in_fork(self):
        self.run_release('v0.1.9-linux.1', success=True)
        args = Path(self.env['GH_CALLS']).read_text().splitlines()
        self.assertEqual(args[:3], ['release', 'create', 'v0.1.9-linux.1'])
        self.assertIn('--draft', args)
        self.assertIn('--verify-tag', args)
        self.assertIn('hacklab01/destruct-o-vision', args)
        self.assertIn('--notes-file', args)
        self.assertEqual(args[args.index('--title') + 1],
                         'Destruct-O-Vision 0.1.9 — unofficial Linux build 1')
        self.assertNotIn('--clobber', args)


if __name__ == '__main__':
    unittest.main()
