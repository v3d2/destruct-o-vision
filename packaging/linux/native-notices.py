"""Collect Debian package notices and exact source references for bundled ELF files."""
import pathlib
import shutil
import subprocess
import sys
import urllib.parse

app = pathlib.Path(sys.argv[1])
destination = app / 'usr/share/doc/destructovision/native-libraries'
destination.mkdir(parents=True, exist_ok=True)
packages = set()
for binary in (app / 'usr').rglob('*'):
    if not binary.is_file() or binary.is_symlink():
        continue
    with binary.open('rb') as stream:
        if stream.read(4) != b'\x7fELF':
            continue
    if binary.name == 'destructovision':
        continue
    result = subprocess.run(['dpkg-query', '-S', f'*/{binary.name}'], text=True, capture_output=True)
    matches = {line.split(': ', 1)[0] for line in result.stdout.splitlines() if ': ' in line}
    if not matches:
        raise SystemExit(f'Cannot find Debian license owner for {binary}')
    packages.update(matches)

references = []
for package in sorted(packages):
    info = subprocess.check_output(
        ['dpkg-query', '-W', '-f=${binary:Package}\t${Version}\t${source:Package}\t${source:Version}', package],
        text=True,
    ).split('\t')
    binary, version, source, source_version = info
    copyright_file = pathlib.Path('/usr/share/doc') / binary.split(':')[0] / 'copyright'
    shutil.copyfile(copyright_file, destination / f'{binary}.copyright')
    url = f'https://snapshot.debian.org/package/{source}/{urllib.parse.quote(source_version, safe="")}/'
    references.append(f'{binary} {version}\nSource: {source} {source_version}\n{url}\n')
shutil.copytree('/usr/share/common-licenses', destination / 'common-licenses', dirs_exist_ok=True)
(destination / 'SOURCES.txt').write_text(
    'Bundled Debian libraries and tools. Source packages include upstream source,\n'
    'Debian patches and build instructions. Download the listed source version\n'
    'from the URL, or enable Debian deb-src entries and use:\n'
    '  apt-get source SOURCE_PACKAGE=SOURCE_VERSION\n\n' + '\n'.join(references)
)
