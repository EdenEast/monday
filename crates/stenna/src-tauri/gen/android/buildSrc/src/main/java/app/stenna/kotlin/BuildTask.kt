import java.io.File
import org.apache.tools.ant.taskdefs.condition.Os
import org.gradle.api.DefaultTask
import org.gradle.api.GradleException
import org.gradle.api.logging.LogLevel
import org.gradle.api.tasks.Input
import org.gradle.api.tasks.TaskAction
import javax.inject.Inject
import org.gradle.process.ExecOperations

abstract class BuildTask : DefaultTask() {
    @get:Inject
    abstract val execOperations: ExecOperations

    @Input
    var rootDirRel: String? = null
    @Input
    var projectDir: String? = null
    @Input
    var target: String? = null
    @Input
    var release: Boolean? = null

    @TaskAction
    fun assemble() {
        val executable = """npm""";
        try {
            runTauriCli(executable)
        } catch (e: Exception) {
            if (Os.isFamily(Os.FAMILY_WINDOWS)) {
                // Try different Windows-specific extensions
                val fallbacks = listOf(
                    "$executable.exe",
                    "$executable.cmd",
                    "$executable.bat",
                )

                var lastException: Exception = e
                for (fallback in fallbacks) {
                    try {
                        runTauriCli(fallback)
                        return
                    } catch (fallbackException: Exception) {
                        lastException = fallbackException
                    }
                }
                throw lastException
            } else {
                throw e;
            }
        }
    }

    fun runTauriCli(executable: String) {
        val rootDirRel = rootDirRel ?: throw GradleException("rootDirRel cannot be null")
        val target = target ?: throw GradleException("target cannot be null")
        val release = release ?: throw GradleException("release cannot be null")
        val args = listOf("run", "--", "tauri", "android", "android-studio-script");

        execOperations.exec {
            workingDir(File(projectDir, rootDirRel))
            executable(executable)
            args(args)
            if (logger.isEnabled(LogLevel.DEBUG)) {
                args("-vv")
            } else if (logger.isEnabled(LogLevel.INFO)) {
                args("-v")
            }
            if (release) {
                args("--release")
            }
            args(listOf("--target", target))
        }.assertNormalExitValue()

        stageTranscribeLibs(rootDirRel, target, release)
    }

    private fun stageTranscribeLibs(rootDirRel: String, target: String, release: Boolean) {
        val (triple, abi) = when (target) {
            "aarch64" -> "aarch64-linux-android" to "arm64-v8a"
            "x86_64" -> "x86_64-linux-android" to "x86_64"
            "armv7" -> "armv7-linux-androideabi" to "armeabi-v7a"
            "i686" -> "i686-linux-android" to "x86"
            else -> throw GradleException("unsupported Android target: $target")
        }
        val profile = if (release) "release" else "debug"
        val targetDir = System.getenv("CARGO_TARGET_DIR")
            ?.takeIf { it.isNotBlank() }
            ?.let(::File)
            ?: File(File(projectDir, rootDirRel), "../../../target").canonicalFile
        val srcDir = File(targetDir, "$triple/$profile/transcribe-libs")
        val libs = srcDir.listFiles { file -> file.isFile && file.name.endsWith(".so") }
            ?.takeIf { it.isNotEmpty() }
            ?: throw GradleException("no transcribe.cpp .so libraries found in ${srcDir.path}")
        val dstDir = File(projectDir, "src/main/jniLibs/$abi")
        dstDir.mkdirs()
        for (lib in libs) {
            lib.copyTo(File(dstDir, lib.name), overwrite = true)
        }
    }
}