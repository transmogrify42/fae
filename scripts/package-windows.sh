#!/bin/bash
# Makes the installer for Windows from a program that is built already. Run it from the
# repository, on Linux with wixl and msitools and on Windows with those from MSYS2:
#
#   scripts/package-windows.sh dist
#
# dist has fae.exe, and gets Fae.msi. Neither is signed. On Windows, `signtool` does that.
set -euo pipefail
dist=$(realpath "${1:?the folder with the program}")
cd "$(dirname "$0")/.."

# Windows doesn't come with the compiler's own libraries.
if objdump -p "$dist/fae.exe" | grep "DLL Name: lib"; then
    echo "The program must not need these libraries" >&2
    exit 1
fi
[ -f "$dist/licenses.txt" ] || cargo about generate --locked --fail \
    -m crates/fae-cli/Cargo.toml packaging/licenses.hbs -o "$dist/licenses.txt"
version=${VERSION:-$(cargo pkgid -p fae-cli | sed 's/.*[#@]//')}
rm -f "$dist/Fae.msi"
wixl -a x64 -D Version="$version" -D Folder="$dist" -o "$dist/Fae.msi" packaging/windows/fae.wxs

# wixl can't do this: `fae` also works in a terminal.
msibuild "$dist/Fae.msi" \
    -q 'CREATE TABLE `Environment` (`Environment` CHAR(72) NOT NULL, `Name` CHAR(255) NOT NULL LOCALIZABLE, `Value` CHAR(255) LOCALIZABLE, `Component_` CHAR(72) NOT NULL PRIMARY KEY `Environment`)' \
    -q "INSERT INTO \`Environment\` (\`Environment\`, \`Name\`, \`Value\`, \`Component_\`) VALUES ('Path', '=-PATH', '[~];[INSTALLDIR]', 'Program')" \
    -q "INSERT INTO \`InstallExecuteSequence\` (\`Action\`, \`Sequence\`) VALUES ('RemoveEnvironmentStrings', 3300)" \
    -q "INSERT INTO \`InstallExecuteSequence\` (\`Action\`, \`Sequence\`) VALUES ('WriteEnvironmentStrings', 5200)"
ls -l "$dist/Fae.msi"
