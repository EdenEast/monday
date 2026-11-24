# PowerShell is always there on Windows; Git's `sh` may not be on the PATH.
set windows-shell := ["powershell.exe", "-NoLogo", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command"]

# List the recipes
default:
    @just --list

# Build Monday
[working-directory: 'crates/monday']
build:
    npm install --no-audit --no-fund
    npm run tauri -- build --no-bundle -- --locked

# Build Monday and run it on your meetings
[working-directory: 'crates/monday']
run: build
    ./src-tauri/target/release/monday

# Cleanup Monday's build directories
[unix]
cleanup:
    if [ -d ./target ]; then rm -rf ./target; fi
    if [ -d ./crates/monday/node_modules ]; then rm -rf ./crates/monday/node_modules; fi
    if [ -d ./crates/monday/src-tauri/target ]; then rm -rf ./crates/monday/src-tauri/target; fi

# Cleanup Monday's build directories
[windows]
cleanup:
    if (Test-Path -LiteralPath ./target -PathType Container) { Remove-Item -LiteralPath ./target -Force -Recurse -ErrorAction Stop }
    if (Test-Path -LiteralPath ./crates/monday/node_modules -PathType Container) { Remove-Item -LiteralPath ./crates/monday/node_modules -Force -Recurse -ErrorAction Stop }
    if (Test-Path -LiteralPath ./crates/monday/src-tauri/target -PathType Container) { Remove-Item -LiteralPath ./crates/monday/src-tauri/target -Force -Recurse -ErrorAction Stop }
