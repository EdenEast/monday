import java.io.File
import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

/** A keystore and its passwords, read from a Gradle signing properties file. */
class Signing(val storeFile: File, val storePassword: String, val keyAlias: String, val keyPassword: String)

/**
 * Signing stays out of the repo (#54). The properties come from the
 * environment variable `env`, then a local gen/android/`local`, then
 * ~/.config/monday/`name`. Null if none is complete.
 */
fun signing(env: String, local: String, name: String): Signing? {
    val file = sequenceOf(
        System.getenv(env)?.takeIf { it.isNotBlank() }?.let { File(it) },
        rootProject.file(local),
        File(
            System.getenv("XDG_CONFIG_HOME")?.takeIf { it.isNotBlank() }
                ?: "${System.getProperty("user.home")}/.config",
            "monday/$name",
        ),
    ).filterNotNull().firstOrNull { it.exists() } ?: return null
    val properties = Properties().apply { file.inputStream().use { load(it) } }
    fun value(key: String) = properties.getProperty(key)?.takeIf { it.isNotBlank() }
    val store = value("storeFile")
        ?.let { File(it).takeIf(File::isAbsolute) ?: File(file.parentFile, it) }
        ?.takeIf { it.exists() }
        ?: return null
    return Signing(
        store,
        value("storePassword") ?: return null,
        value("keyAlias") ?: return null,
        value("keyPassword") ?: return null,
    )
}

val releaseSigning = signing("MONDAY_KEYSTORE_PROPERTIES", "keystore.properties", "android-keystore.properties")
val hasReleaseSigning = releaseSigning != null
// Optional: a shared debug key lets debug builds from any machine update each
// other. Without one, Gradle's own per-machine debug key signs them.
val debugSigning = signing(
    "MONDAY_DEBUG_KEYSTORE_PROPERTIES",
    "debug-keystore.properties",
    "android-debug-keystore.properties",
)

android {
    compileSdk = 36
    namespace = "app.monday"
    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "false"
        applicationId = "app.monday"
        minSdk = 26
        targetSdk = 36
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
    }
    signingConfigs {
        for ((name, keys) in listOf("release" to releaseSigning, "sharedDebug" to debugSigning)) {
            if (keys == null) continue
            create(name) {
                storeFile = keys.storeFile
                storePassword = keys.storePassword
                keyAlias = keys.keyAlias
                keyPassword = keys.keyPassword
            }
        }
    }
    buildTypes {
        getByName("debug") {
            applicationIdSuffix = ".debug"
            // The Tauri CLI writes applicationIdSuffix here from
            // tauri.android.conf.json, so a debug build installs beside the
            // release app (app.monday.debug). Its name is in src/debug.
            if (debugSigning != null) {
                signingConfig = signingConfigs.getByName("sharedDebug")
            }
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
            packaging {
                jniLibs.keepDebugSymbols.add("*/arm64-v8a/*.so")
                jniLibs.keepDebugSymbols.add("*/armeabi-v7a/*.so")
                jniLibs.keepDebugSymbols.add("*/x86/*.so")
                jniLibs.keepDebugSymbols.add("*/x86_64/*.so")
            }
        }
        getByName("release") {
            if (hasReleaseSigning) {
                signingConfig = signingConfigs.getByName("release")
            }
            optimization {
               enable = true
            }
            proguardFiles(
                *fileTree(".") {
                  include("**/*.pro")
                  exclude("build/**")
                }.files.toTypedArray()
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    buildFeatures {
        buildConfig = true
    }
}

if (!hasReleaseSigning) {
    tasks.matching { it.name.contains("Release") && (it.name.startsWith("package") || it.name.startsWith("assemble")) }
        .configureEach {
            doFirst {
                throw org.gradle.api.GradleException(
                    "Android release signing is not configured. Run `just android-keystore` or set " +
                        "MONDAY_KEYSTORE_PROPERTIES (with storeFile, storePassword, keyAlias, keyPassword)."
                )
            }
        }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_1_8
    }
}

rust {
    rootDirRel = "../../../"
}

dependencies {
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

apply(from = file("tauri.build.gradle.kts"))
