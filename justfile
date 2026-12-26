# PowerShell is always there on Windows; Git's `sh` may not be on the PATH.
set windows-shell := ["powershell.exe", "-NoLogo", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command"]

# List the recipes
default:
    @just --list

# Test the script Stenna runs inside Obsidian (needs node)
test-obsidian-js:
    node --test crates/core/src/obsidian/note.test.mjs

# Build Stenna
[linux]
[windows]
[working-directory: 'crates/stenna']
build:
    npm install --no-audit --no-fund
    npm run tauri -- build --no-bundle -- --locked

# Build Stenna
[macos]
build:
    cd crates/stenna && npm install --no-audit --no-fund && npm run tauri -- build --bundles app -- --locked

# Build Stenna and run it on your meetings
[linux]
[windows]
[working-directory: 'crates/stenna']
run: build
    ../../target/release/stenna

# Build Stenna and run it on your meetings
[macos]
run: build
    open target/release/bundle/macos/Stenna.app

# Build the Windows installer, in target/release/bundle/nsis/
[windows]
[working-directory: 'crates/stenna']
installer: build
    ./scripts/vc-runtime.ps1
    npm run tauri -- bundle --config src-tauri/tauri.installer.conf.json

# Build the Linux AppImage, in target/release/bundle/appimage/
[linux]
[working-directory: 'crates/stenna']
appimage: build
    npm run tauri -- bundle --bundles appimage --config src-tauri/tauri.appimage.conf.json

# Build Stenna in debug mode (pass `--no-default-features` to skip llama.cpp)
[linux]
[windows]
[working-directory: 'crates/stenna']
build-debug *args:
    npm install --no-audit --no-fund
    npm run tauri -- build --debug --no-bundle -- --locked {{ args }}

# Build Stenna in debug mode (pass `--no-default-features` to skip llama.cpp)
[macos]
build-debug *args:
    cd crates/stenna && npm install --no-audit --no-fund && npm run tauri -- build --debug --bundles app -- --locked {{ args }}

# Build Stenna in debug mode and run it on your meetings
[linux]
[windows]
[working-directory: 'crates/stenna']
run-debug *args: (build-debug args)
    ../../target/debug/stenna

# Build Stenna in debug mode without llama.cpp (faster local iteration)
build-debug-fast: (build-debug "--no-default-features")

# Build and run Stenna in debug mode without llama.cpp
[linux]
[windows]
[working-directory: 'crates/stenna']
run-debug-fast: build-debug-fast
    ../../target/debug/stenna

# Build and run Stenna in debug mode without llama.cpp
[macos]
run-debug-fast: build-debug-fast
    open target/debug/bundle/macos/Stenna.app

# Build Stenna in debug mode and run it on your meetings
[macos]
run-debug *args: (build-debug args)
    open target/debug/bundle/macos/Stenna.app

[working-directory: 'crates/stenna']
debug: run-debug

# Run Stenna in debug mode and open the quick setup guide (saves choices)
[linux]
[windows]
[working-directory: 'crates/stenna']
welcome: build-debug
    ../../target/debug/stenna --welcome

# Run Stenna in debug mode and open the quick setup guide (saves choices)
[macos]
welcome: build-debug
    open -n target/debug/bundle/macos/Stenna.app --args --welcome

# Run Stenna in debug mode and preview the quick setup guide without saving changes
[linux]
[windows]
[working-directory: 'crates/stenna']
welcome-preview: build-debug
    ../../target/debug/stenna --welcome-preview

# Run Stenna in debug mode and preview the quick setup guide without saving changes
[macos]
welcome-preview: build-debug
    open -n target/debug/bundle/macos/Stenna.app --args --welcome-preview

# Run Stenna in debug mode against a fresh temporary data folder and isolated WebView profile
[windows]
welcome-clean: build-debug
    $dir = Join-Path (Get-Location) ("target/tmp-welcome-" + [guid]::NewGuid().ToString("N").Substring(0, 8)); New-Item -ItemType Directory -Force -Path $dir | Out-Null; $env:STENNA_DATA_DIR = $dir; $env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $dir "webview"; ./target/debug/stenna.exe

[linux]
welcome-clean: build-debug
    dir="$(mktemp -d "${PWD}/target/tmp-welcome-XXXXXX")" && STENNA_DATA_DIR="$dir" ./target/debug/stenna

[macos]
welcome-clean: build-debug
    dir="$(mktemp -d "${PWD}/target/tmp-welcome-XXXXXX")" && open -n --env STENNA_DATA_DIR="$dir" target/debug/bundle/macos/Stenna.app

# Serve the user guide website, reloading as you edit (needs node)
[working-directory: 'docs']
docs:
    npm install --no-audit --no-fund
    npm run dev -- --open

# Take the README and docs screenshots, into target/screenshots
[working-directory: 'crates/stenna']
screenshots:
    npm install --no-audit --no-fund
    node scripts/screenshots.mjs

# Replace the screenshots on the `media` branch, which the README and docs link to
[unix]
screenshots-publish remote="origin": screenshots
    #!/usr/bin/env bash
    # One commit with no history, force-pushed, so old images never pile up
    # in the repository. Nothing is pushed when the images have not changed.
    set -euo pipefail
    tmp="$(mktemp -d)"
    trap 'rm -rf "$tmp"' EXIT
    mkdir -p "$tmp/tree/screenshots"
    cp target/screenshots/*.png "$tmp/tree/screenshots/"
    export GIT_INDEX_FILE="$tmp/index"
    git --work-tree="$tmp/tree" add --all
    tree="$(git write-tree)"
    if git fetch --quiet "{{ remote }}" media 2>/dev/null && [ "$(git rev-parse 'FETCH_HEAD^{tree}')" = "$tree" ]; then
        echo "The media branch already has these screenshots."
        exit 0
    fi
    commit="$(git commit-tree "$tree" -m "media: screenshots for the README and docs")"
    git push --force "{{ remote }}" "$commit:refs/heads/media"

# Check the macOS code from Linux. It compiles Rust and llama.cpp for a Mac, but links nothing and runs nothing
[linux]
macos-check:
    #!/usr/bin/env bash
    set -euo pipefail
    target="$PWD/target/macos-check"
    # transcribe.cpp does not build without Apple's SDK, and a check does not
    # link it, so empty files stand in for its libraries.
    transcribe="$target/transcribe"
    mkdir -p "$transcribe/lib" "$transcribe/include"
    touch "$transcribe/lib/libtranscribe.0.dylib" "$transcribe/lib/libggml-cpu.so"
    echo '{"shared":true,"lib_dir":"lib","include_dir":"include","module_dir":"lib","libraries":["transcribe"]}' \
        > "$transcribe/lib/transcribe-link.json"
    check() {
        TRANSCRIBE_DIR="$transcribe" CMAKE_DISABLE_FIND_PACKAGE_OpenSSL=ON CARGO_TARGET_DIR="$target" \
            nix develop .#macos --command \
            cargo-zigbuild clippy --locked --target aarch64-apple-darwin "$@"
    }
    check -p stenna-cli -p stenna-core --all-features
    # Tauri embeds the built page.
    [ -d crates/stenna/dist ] || (cd crates/stenna && npm install --no-audit --no-fund && npm run build)
    check --manifest-path crates/stenna/src-tauri/Cargo.toml

# Android tooling comes from the flake's `android` shell.
android := "nix develop .#android --command"
# Where `stenna-cli` goes on the device.
android_dir := "/data/local/tmp/stenna"

# Build stenna-cli for Android: abi is x86_64 (emulator) or arm64-v8a (phone)
[unix]
android-cli abi="x86_64":
    {{ android }} cargo ndk -t {{ abi }} -P 26 build --release -p stenna-cli

# Build stenna-cli and copy it to the connected device or emulator
[unix]
android-push abi="x86_64": (android-cli abi)
    #!/usr/bin/env bash
    set -euo pipefail
    case "{{ abi }}" in
        x86_64) triple=x86_64-linux-android ;;
        arm64-v8a) triple=aarch64-linux-android ;;
        *) echo "unknown abi: {{ abi }}" >&2; exit 1 ;;
    esac
    {{ android }} sh -c '
        adb shell mkdir -p {{ android_dir }}/data
        adb push target/'"$triple"'/release/stenna-cli {{ android_dir }}/
        adb push target/'"$triple"'/release/transcribe-libs/*.so {{ android_dir }}/
    '

# Run the pushed stenna-cli on the device, with its data in the device folder
[unix]
android-run *args:
    {{ android }} adb shell "cd {{ android_dir }} && LD_LIBRARY_PATH=. ./stenna-cli --data-dir data {{ args }}"

# Build the Android app as a debug APK, "Stenna Debug" (app.stenna.debug), which installs beside the release app: abi is arm64-v8a (phone) or x86_64 (emulator)
[unix]
android-apk abi="arm64-v8a":
    #!/usr/bin/env bash
    set -euo pipefail
    case "{{ abi }}" in
        x86_64) target=x86_64 ;;
        arm64-v8a) target=aarch64 ;;
        *) echo "unknown abi: {{ abi }}" >&2; exit 1 ;;
    esac
    # Clear stale libraries from other ABIs; Gradle's BuildTask copies the
    # shared transcribe.cpp libraries from transcribe-libs/ into jniLibs/<abi>/.
    rm -rf crates/stenna/src-tauri/gen/android/app/src/main/jniLibs
    cd crates/stenna
    # Gradle packs into the old APK in place and keeps its dead space.
    rm -rf src-tauri/gen/android/app/build/outputs/apk
    npm install --no-audit --no-fund
    # Without debug info: with it the Rust library is over 300 MB, too big
    # to send to a phone.
    CARGO_PROFILE_DEV_DEBUG=false CARGO_PROFILE_DEV_STRIP=debuginfo \
        nix develop ../..#android --command \
        npm run tauri -- android build --debug --apk --target "$target"
    # Named by ABI, so the phone's and the emulator's APKs can sit side by side.
    cd ../..
    mkdir -p target/android-apk
    apk=target/android-apk/stenna-{{ abi }}-debug.apk
    cp crates/stenna/src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk "$apk"
    echo "$PWD/$apk"

# Install the debug APK on the connected device or emulator (set ANDROID_SERIAL to pick one)
[unix]
android-install abi="arm64-v8a":
    {{ android }} adb install -r target/android-apk/stenna-{{ abi }}-debug.apk

# Create a local Android signing keystore outside the repo (idempotent): kind is release or debug
[unix]
android-keystore kind="release":
    #!/usr/bin/env bash
    set -euo pipefail
    dir="${XDG_CONFIG_HOME:-$HOME/.config}/stenna"
    case "{{ kind }}" in
        release) name=android-release.jks; props="$dir/android-keystore.properties" ;;
        # Optional: shared so debug builds from any machine update each other.
        debug) name=android-debug.jks; props="$dir/android-debug-keystore.properties" ;;
        *) echo "unknown kind: {{ kind }}" >&2; exit 1 ;;
    esac
    keystore="$dir/$name"
    if [ -e "$keystore" ] || [ -e "$props" ]; then
        echo "Keystore already exists:"
        [ -e "$keystore" ] && echo "  $keystore"
        [ -e "$props" ] && echo "  $props"
        exit 0
    fi
    mkdir -p "$dir"
    chmod 700 "$dir"
    password="$(dd if=/dev/urandom bs=24 count=1 2>/dev/null | od -An -tx1 | tr -d ' \n')"
    umask 077
    {{ android }} keytool -genkeypair -v \
        -keystore "$keystore" \
        -storetype PKCS12 \
        -alias stenna \
        -keyalg RSA \
        -keysize 4096 \
        -validity 10000 \
        -storepass "$password" \
        -keypass "$password" \
        -dname "CN=Stenna, O=Stenna"
    printf 'storeFile=%s\nstorePassword=%s\nkeyAlias=stenna\nkeyPassword=%s\n' \
        "$name" "$password" "$password" > "$props"
    chmod 600 "$keystore" "$props"
    echo "Created {{ kind }} keystore at $keystore"
    echo "Signing properties saved to $props (back both up outside the repo)."

# Build the Android app as a release-signed APK: abi is arm64-v8a (phone) or x86_64 (emulator)
[unix]
android-release abi="arm64-v8a":
    #!/usr/bin/env bash
    set -euo pipefail
    case "{{ abi }}" in
        x86_64) target=x86_64 ;;
        arm64-v8a) target=aarch64 ;;
        *) echo "unknown abi: {{ abi }}" >&2; exit 1 ;;
    esac
    rm -rf crates/stenna/src-tauri/gen/android/app/src/main/jniLibs
    cd crates/stenna
    rm -rf src-tauri/gen/android/app/build/outputs/apk
    npm install --no-audit --no-fund
    CARGO_PROFILE_RELEASE_STRIP=symbols \
        nix develop ../..#android --command \
        npm run tauri -- android build --apk --target "$target"
    cd ../..
    mkdir -p target/android-apk
    apk=target/android-apk/stenna-{{ abi }}-release.apk
    cp crates/stenna/src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release.apk "$apk"
    {{ android }} sh -c '"$ANDROID_HOME"/build-tools/*/apksigner verify --print-certs "$1"' -- "$apk"
    ls -lh "$apk"

# Install the release-signed APK on the connected device or emulator (set ANDROID_SERIAL to pick one)
[unix]
android-install-release abi="arm64-v8a":
    {{ android }} adb install -r target/android-apk/stenna-{{ abi }}-release.apk

# Start a headless emulator, creating its virtual device on first use
[unix]
android-emulator:
    #!/usr/bin/env bash
    set -euo pipefail
    {{ android }} sh -c '
        if ! avdmanager list avd -c 2>/dev/null | grep -qx stenna; then
            echo no | avdmanager create avd -n stenna -d pixel_7 \
                -k "system-images;android-36;default;x86_64"
            sed -i "s/^hw.ramSize=.*/hw.ramSize=4096/" ~/.android/avd/stenna.avd/config.ini
        fi
        exec emulator -avd stenna -no-window -no-audio -no-boot-anim -no-snapshot \
            -gpu swiftshader_indirect -partition-size 8192 -cores 4
    '

# Cleanup Stenna's build directories
[unix]
cleanup:
    if [ -d ./target ]; then rm -rf ./target; fi
    if [ -d ./crates/stenna/node_modules ]; then rm -rf ./crates/stenna/node_modules; fi
    if [ -d ./crates/stenna/src-tauri/target ]; then rm -rf ./crates/stenna/src-tauri/target; fi

# Cleanup Stenna's build directories
[windows]
cleanup:
    if (Test-Path -LiteralPath ./target -PathType Container) { Remove-Item -LiteralPath ./target -Force -Recurse -ErrorAction Stop }
    if (Test-Path -LiteralPath ./crates/stenna/node_modules -PathType Container) { Remove-Item -LiteralPath ./crates/stenna/node_modules -Force -Recurse -ErrorAction Stop }
    if (Test-Path -LiteralPath ./crates/stenna/src-tauri/target -PathType Container) { Remove-Item -LiteralPath ./crates/stenna/src-tauri/target -Force -Recurse -ErrorAction Stop }
