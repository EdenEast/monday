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
