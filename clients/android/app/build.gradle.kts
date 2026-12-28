import groovy.json.JsonSlurper
import java.io.File
import java.io.OutputStream
import java.security.DigestInputStream
import java.security.MessageDigest
import java.util.zip.ZipFile
import java.util.zip.ZipInputStream
import javax.inject.Inject
import javax.xml.parsers.DocumentBuilderFactory
import org.gradle.api.artifacts.component.ModuleComponentIdentifier
import org.gradle.api.artifacts.dsl.DependencyHandler
import org.gradle.api.artifacts.result.ResolvedArtifactResult
import org.gradle.api.artifacts.type.ArtifactTypeDefinition
import org.gradle.maven.MavenModule
import org.gradle.maven.MavenPomArtifact
import org.w3c.dom.Element

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.kotlin.serialization)
}

val productVersion = rootDir.resolve("../../VERSION").readText().trim()

/** The numbers that the app and the runtime agree on, under the names of the C header. */
val runtimeNumbers = Regex("#define (KODOSI_\\w+) (-?\\d+)")
    .findAll(rootDir.resolve("../apple/Sources/KodosiKit/kodosi_runtime.h").readText())
    .map { it.destructured }
val buildNumber = providers.environmentVariable("KODOSI_BUILD").orElse("1").get().toIntOrNull()?.takeIf { it in 1..99 }
    ?: error("KODOSI_BUILD must be a number from 1 to 99.")
val ghostty = rootDir.resolve("../../third_party/ghostty")
val certificateVerifier = Regex("name = \"rustls-platform-verifier-android\"\nversion = \"([^\"]+)\"")
    .find(rootDir.resolve("../../runtime/Cargo.lock").readText())?.groupValues?.get(1)
check(certificateVerifier == libs.versions.rustlsPlatformVerifier.get()) {
    "rustlsPlatformVerifier in libs.versions.toml must be $certificateVerifier, " +
        "the version of rustls-platform-verifier-android in runtime/Cargo.lock."
}
val runtimeLibraries = layout.buildDirectory.dir("runtime")
val debugBackend = providers.environmentVariable("KODOSI__BACKEND__API").orElse("http://127.0.0.1:5180")
val debugIssuer = providers.environmentVariable("KODOSI__AUTH__ISSUER").orElse("http://127.0.0.1:8284/realms/kodosi")
val releaseKey = listOf(
    "KODOSI_ANDROID_KEYSTORE",
    "KODOSI_ANDROID_STORE_PASSWORD",
    "KODOSI_ANDROID_KEY_ALIAS",
    "KODOSI_ANDROID_KEY_PASSWORD"
).associateWith { providers.environmentVariable(it).orNull }
check(releaseKey.values.all { it == null } || releaseKey.values.all { !it.isNullOrBlank() }) {
    "Set all four KODOSI_ANDROID signing variables, or leave all four unset for an unsigned build."
}
val firebase = providers.fileContents(layout.projectDirectory.file("google-services.json")).asText.orNull?.let {
    runCatching { JsonSlurper().parseText(it) as? Map<*, *> }.getOrNull()
        ?: error("app/google-services.json must be a Google services configuration.")
}

fun quoted(value: String) = "\"" + value.replace("\\", "\\\\").replace("\"", "\\\"") + "\""

fun firebaseFields(packageName: String): Map<String, String> {
    val project = firebase?.get("project_info") as? Map<*, *>
    val client = (firebase?.get("client") as? List<*>)?.filterIsInstance<Map<*, *>>()?.firstOrNull {
        val info = it["client_info"] as? Map<*, *>
        val android = info?.get("android_client_info") as? Map<*, *>
        android?.get("package_name") == packageName
    }
    val info = client?.get("client_info") as? Map<*, *>
    val key = (client?.get("api_key") as? List<*>)?.filterIsInstance<Map<*, *>>()?.firstOrNull()
    val fields = mapOf(
        "FIREBASE_APPLICATION_ID" to (info?.get("mobilesdk_app_id") as? String).orEmpty(),
        "FIREBASE_API_KEY" to (key?.get("current_key") as? String).orEmpty(),
        "FIREBASE_PROJECT_ID" to (project?.get("project_id") as? String).orEmpty(),
        "FIREBASE_SENDER_ID" to (project?.get("project_number") as? String).orEmpty()
    )
    if (client == null) return fields.mapValues { "" }
    check(fields.values.all { it.isNotBlank() }) {
        "app/google-services.json must supply the Firebase app, API key, project and sender."
    }
    return fields
}

if (providers.gradleProperty("kodosiPlay").isPresent) {
    check(providers.environmentVariable("KODOSI_BUILD").isPresent) {
        "Choose an explicit KODOSI_BUILD for Google Play."
    }
    check(releaseKey.values.all { it != null }) { "Set the four KODOSI_ANDROID signing variables for Google Play." }
    check(firebaseFields("com.kodosi.mobile").values.all { it.isNotBlank() }) {
        "Google Play builds require the release Firebase client in app/google-services.json."
    }
}

android {
    namespace = "com.kodosi.mobile"
    compileSdk {
        val (api, minor) = libs.versions.compileSdk.get().split('.').map(String::toInt)
        version = release(api) { minorApiLevel = minor }
    }
    buildToolsVersion = libs.versions.buildTools.get()
    ndkVersion = libs.versions.ndk.get()

    defaultConfig {
        applicationId = "com.kodosi.mobile"
        runtimeNumbers.forEach { (name, number) -> buildConfigField("int", name, number) }
        minSdk = libs.versions.minSdk.get().toInt()
        targetSdk = libs.versions.targetSdk.get().toInt()
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        versionName = productVersion
        versionCode = productVersion.split(".").map(String::toInt).let { (major, minor, patch) ->
            (major * 1_000_000 + minor * 1_000 + patch) * 100 + buildNumber
        }
        ndk { abiFilters += "arm64-v8a" }
    }

    if (releaseKey.values.all { it != null }) {
        signingConfigs.create("distribution") {
            val path = File(releaseKey.getValue("KODOSI_ANDROID_KEYSTORE")!!)
            check(path.isAbsolute && path.isFile) { "KODOSI_ANDROID_KEYSTORE must name an existing absolute file." }
            storeFile = path
            storePassword = releaseKey.getValue("KODOSI_ANDROID_STORE_PASSWORD")
            keyAlias = releaseKey.getValue("KODOSI_ANDROID_KEY_ALIAS")
            keyPassword = releaseKey.getValue("KODOSI_ANDROID_KEY_PASSWORD")
        }
    }

    buildTypes {
        debug {
            applicationIdSuffix = ".debug"
            firebaseFields("com.kodosi.mobile.debug").forEach { (name, value) ->
                buildConfigField("String", name, quoted(value))
            }
            buildConfigField("String", "DEBUG_BACKEND_API", quoted(debugBackend.get()))
            buildConfigField("String", "DEBUG_AUTH_ISSUER", quoted(debugIssuer.get()))
            externalNativeBuild {
                cmake { arguments += "-DKODOSI_RUNTIME_DIR=${runtimeLibraries.get().dir("dev").asFile}" }
            }
        }
        release {
            signingConfig = signingConfigs.findByName("distribution")
            firebaseFields("com.kodosi.mobile").forEach { (name, value) ->
                buildConfigField("String", name, quoted(value))
            }
            optimization { enable = true }
            buildConfigField("String", "DEBUG_BACKEND_API", "\"\"")
            buildConfigField("String", "DEBUG_AUTH_ISSUER", "\"\"")
            externalNativeBuild {
                cmake { arguments += "-DKODOSI_RUNTIME_DIR=${runtimeLibraries.get().dir("release").asFile}" }
            }
        }
    }

    sourceSets {
        getByName("main") {
            assets.directories += layout.buildDirectory.dir("talk-models").get().asFile.path
            // What every app runs in a page of the canvas.
            assets.directories += rootDir.resolve("../assets/canvas").path
        }
        getByName("debug") { jniLibs.directories += runtimeLibraries.get().dir("dev").asFile.path }
        getByName("release") { jniLibs.directories += runtimeLibraries.get().dir("release").asFile.path }
        getByName("test") {
            resources.directories += rootDir.resolve("../../runtime/src/chat/fixtures/clients").path
            resources.directories += rootDir.resolve("../../protocol").path
        }
        getByName("androidTest") { assets.directories += ghostty.resolve("Tests/GhosttyKitTest/Resources").path }
    }

    externalNativeBuild {
        cmake {
            path = file("src/main/cpp/CMakeLists.txt")
            version = libs.versions.cmake.get()
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_21
        targetCompatibility = JavaVersion.VERSION_21
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    androidResources { generateLocaleConfig = true }
    bundle { language { enableSplit = false } }

    lint {
        warningsAsErrors = true
        abortOnError = true
        checkDependencies = false
        disable += listOf(
            "GradleDependency",
            "NewerVersionAvailable",
            "AndroidGradlePluginVersion",
            "OldTargetApi",
            "ChromeOsAbiSupport"
        )
    }

    testOptions {
        unitTests.isReturnDefaultValues = false
        unitTests.isIncludeAndroidResources = true
        // Robolectric loads its native runtime in the test JVM.
        unitTests.all { it.jvmArgs("--enable-native-access=ALL-UNNAMED") }
    }
}

kotlin {
    compilerOptions { allWarningsAsErrors = true }
}

abstract class CollectNotices @Inject constructor(private val files: FileSystemOperations) : DefaultTask() {
    @get:InputDirectory
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val documentViews: DirectoryProperty

    @get:InputDirectory
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val notesViews: DirectoryProperty

    @get:InputFiles
    @get:PathSensitive(PathSensitivity.NAME_ONLY)
    abstract val notices: ConfigurableFileCollection

    @get:InputFiles
    @get:PathSensitive(PathSensitivity.NAME_ONLY)
    abstract val ghosttyNotices: ConfigurableFileCollection

    @get:InputDirectory
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val rustNotices: DirectoryProperty

    @get:OutputDirectory
    abstract val output: DirectoryProperty

    @TaskAction
    fun collect() {
        files.sync {
            into(output)
            from(notices) { into("licenses") }
            from(ghosttyNotices) { into("licenses/Ghostty") }
            from(rustNotices) { into("licenses/Rust") }
            from(documentViews) { into("documents") }
            from(documentViews.file("licenses.md")) { into("licenses/Documents") }
            from(notesViews) { into("notes") }
        }
    }
}

abstract class CollectFonts @Inject constructor(private val files: FileSystemOperations) : DefaultTask() {
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.NAME_ONLY)
    abstract val letters: ConfigurableFileCollection

    @get:OutputDirectory
    abstract val output: DirectoryProperty

    @TaskAction
    fun collect() {
        files.sync {
            into(output.dir("font"))
            from(letters) {
                rename {
                    "kodosi_nf_" + it.removePrefix("KodosiNF-").removeSuffix(".otf").lowercase() +
                        ".otf"
                }
            }
        }
    }
}

abstract class CollectJvmNotices @Inject constructor(private val files: FileSystemOperations) : DefaultTask() {
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.NAME_ONLY)
    abstract val poms: ListProperty<File>

    @get:InputFiles
    @get:PathSensitive(PathSensitivity.NAME_ONLY)
    abstract val archives: ConfigurableFileCollection

    @get:InputFiles
    @get:PathSensitive(PathSensitivity.NAME_ONLY)
    abstract val parents: ListProperty<File>

    @get:InputDirectory
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val rustNotices: DirectoryProperty

    @get:InputDirectory
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val additionalNotices: DirectoryProperty

    @get:OutputDirectory
    abstract val output: DirectoryProperty

    @TaskAction
    fun collect() {
        files.delete { delete(output) }
        val directory = output.get().asFile.resolve("licenses/JVM").apply { mkdirs() }
        files.copy {
            from(additionalNotices)
            into(directory)
        }
        val readPom = pomReader()
        val inherited = parents.get().map(readPom).associateBy { it.coordinate() }
        val ownLicenses = mutableListOf<String>()
        val inventory = poms.get().sortedBy { it.name }.joinToString("\n\n") { pom ->
            val project = readPom(pom)
            val licenses = project.licenses(inherited)
            val verifier = project.coordinate().startsWith("org.rustls:rustls-platform-verifier:")
            val notice = when {
                verifier -> "MIT; see rustls-platform-verifier-MIT.txt."

                licenses.any { it.text("url").contains("apache.org/licenses/LICENSE-2.0") } ->
                    "Apache-2.0; see Apache-2.0.txt."

                project.coordinate().startsWith("androidx.datastore:datastore-preferences-external-protobuf:") &&
                    licenses.any { it.text("name") == "BSD-3-Clause" } ->
                    "BSD-3-Clause; see protobuf-BSD-3-Clause.txt."

                project.coordinate().startsWith("com.onyx.android.sdk:") &&
                    licenses.any { it.text("name") == "BSD-3" } ->
                    "BSD-3-Clause; see Onyx-BSD-3-Clause.txt."

                project.coordinate().startsWith("org.reactivestreams:reactive-streams:") &&
                    licenses.any { it.text("name") == "CC0" } -> "CC0 1.0 Universal (public domain dedication)."

                licenses.any {
                    it.text("name") == "Android Software Development Kit License" &&
                        it.text("url") == "https://developer.android.com/studio/terms.html"
                } ->
                    "Android Software Development Kit License; see Google-Android-SDK.txt."

                licenses.any { it.text("url").contains("opensource.org/licenses/MIT") } -> {
                    ownLicenses += pom.name.removeSuffix(".pom")
                    "MIT; see the license file of its archive."
                }

                else -> error("Package the declared license of ${pom.name} before adding this dependency.")
            }
            buildString {
                appendLine(project.text("name").ifBlank { pom.name.removeSuffix(".pom") })
                appendLine(pom.name.removeSuffix(".pom"))
                appendLine(project.text("url"))
                licenses.forEach { appendLine("${it.text("name")}: ${it.text("url")}") }
                if (verifier) {
                    appendLine("MIT OR Apache-2.0, from the matching Rust crate.")
                }
                append("Distributed under $notice")
            }
        }
        directory.resolve("Dependencies.txt").writeText(inventory + "\n")
        val apache = rustNotices.get().asFile.walkTopDown()
            .filter { it.isFile && it.name.contains("apache", ignoreCase = true) }
            .map { it.readText() }
            .firstOrNull { it.contains("Version 2.0") && it.contains("END OF TERMS AND CONDITIONS") }
        checkNotNull(apache) { "The runtime notices must contain the full Apache-2.0 license." }
        directory.resolve("Apache-2.0.txt").writeText(apache)
        val verifier = rustNotices.get().asFile.walkTopDown()
            .firstOrNull { it.isFile && it.name.startsWith("LICENSE-MIT-rustls-platform-verifier-android-") }
        checkNotNull(verifier) { "Package the Android certificate verifier's MIT license." }
        verifier.copyTo(directory.resolve("rustls-platform-verifier-MIT.txt"), overwrite = true)
        val digest = MessageDigest.getInstance("SHA-256")
        val notice = Regex("(^|/)(license|notice|copying)([.-][^/]*)?$", RegexOption.IGNORE_CASE)
        archives.files.sortedBy { it.name }.forEach { archive ->
            DigestInputStream(archive.inputStream(), digest).use { it.transferTo(OutputStream.nullOutputStream()) }
            val prefix = "${archive.name}-${digest.digest().toHexString(endIndex = 6)}"
            fun save(name: String, input: java.io.InputStream) {
                directory.resolve("$prefix-${name.replace('/', '_')}").outputStream().use { input.transferTo(it) }
            }
            ZipFile(archive).use { zip ->
                zip.entries().asSequence().filterNot { it.isDirectory }.forEach { entry ->
                    if (notice.containsMatchIn(entry.name)) {
                        zip.getInputStream(entry).use { save(entry.name, it) }
                    } else if (entry.name == "classes.jar") {
                        ZipInputStream(zip.getInputStream(entry)).use { jar ->
                            generateSequence { jar.nextEntry }.forEach { nested ->
                                if (!nested.isDirectory && notice.containsMatchIn(nested.name)) save(nested.name, jar)
                            }
                        }
                    }
                }
            }
        }
        val packaged = directory.list().orEmpty()
        ownLicenses.forEach { name ->
            check(packaged.any { it.startsWith("$name.") && it.contains("license", ignoreCase = true) }) {
                "Package the MIT license of $name."
            }
        }
    }

    fun parentPoms(resolver: DependencyHandler, modules: List<File>): List<File> {
        val readPom = pomReader()
        val pending = ArrayDeque(modules)
        val seen = mutableSetOf<String>()
        val inherited = mutableListOf<File>()
        while (pending.isNotEmpty()) {
            val project = readPom(pending.removeFirst())
            if (project.children("licenses").isNotEmpty()) continue
            val parent = project.children("parent").firstOrNull() ?: continue
            if (!seen.add(parent.coordinate())) continue
            val metadata = resolver.createArtifactResolutionQuery()
                .forModule(parent.text("groupId"), parent.text("artifactId"), parent.text("version"))
                .withArtifacts(MavenModule::class.java, MavenPomArtifact::class.java).execute()
            val component = metadata.resolvedComponents.singleOrNull()
            checkNotNull(component) { "Could not read the license parent ${parent.coordinate()}." }
            val artifact = component.getArtifacts(MavenPomArtifact::class.java).single()
            check(artifact is ResolvedArtifactResult) { "Could not read the license parent ${parent.coordinate()}." }
            inherited.add(artifact.file)
            pending.add(artifact.file)
        }
        return inherited
    }

    private fun pomReader(): (File) -> Element {
        val reader = DocumentBuilderFactory.newDefaultInstance().apply {
            setFeature("http://apache.org/xml/features/disallow-doctype-decl", true)
            isExpandEntityReferences = false
        }.newDocumentBuilder()
        return { reader.parse(it).documentElement }
    }

    private fun Element.coordinate(): String {
        val parent = children("parent").firstOrNull()
        return listOf(
            text("groupId").ifBlank { parent?.text("groupId").orEmpty() },
            text("artifactId"),
            text("version").ifBlank { parent?.text("version").orEmpty() }
        ).joinToString(":")
    }

    private fun Element.licenses(inherited: Map<String, Element>, seen: Set<String> = emptySet()): List<Element> {
        check(coordinate() !in seen && seen.size < 16) { "Cyclic license inheritance in ${coordinate()}." }
        val own = children("licenses").flatMap { it.children("license") }
        if (own.isNotEmpty()) return own
        val parent = children("parent").firstOrNull()?.coordinate() ?: return emptyList()
        return inherited[parent]?.licenses(inherited, seen + coordinate()).orEmpty()
    }

    private fun Element.children(name: String): List<Element> =
        (0 until childNodes.length).mapNotNull { childNodes.item(it) as? Element }.filter { it.tagName == name }

    private fun Element.text(name: String): String = children(name).firstOrNull()?.textContent?.trim().orEmpty()
}

val ghosttyComponents = JsonSlurper().parse(ghostty.resolve("ThirdPartyNotices/android-vt-inventory.json"))
    .let { (it as Map<*, *>)["components"] as List<*> }
    .flatMap { (it as Map<*, *>)["notices"] as List<*> }
    .map { ghostty.resolve("ThirdPartyNotices/licenses/$it") }
    .filter { it.isFile }

val collectNotices = tasks.register<CollectNotices>("collectNotices") {
    documentViews = layout.buildDirectory.dir("document-views")
    notesViews = layout.buildDirectory.dir("notes-views")
    notices.from(rootDir.resolve("../apple/Notices").listFiles { file -> file.extension == "txt" })
    notices.from(rootDir.resolve("../assets/talk").listFiles { file -> file.extension == "txt" })
    notices.from(ghostty.resolve("ThirdPartyNotices/licenses/jetbrains-mono-OFL-1.1.txt"))
    ghosttyNotices.from(ghostty.resolve("LICENSE-GHOSTTY"))
    ghosttyNotices.from(ghostty.resolve("THIRD_PARTY_NOTICES.md"))
    ghosttyNotices.from(ghosttyComponents)
    rustNotices = layout.buildDirectory.dir("rust-notices")
    output = layout.buildDirectory.dir("generated/notices")
}

val collectFonts = tasks.register<CollectFonts>("collectFonts") {
    letters.from(
        rootDir.resolve("../assets/fonts").listFiles { file ->
            file.name.startsWith("KodosiNF-") &&
                file.extension == "otf"
        }
    )
    output = layout.buildDirectory.dir("generated/fonts")
}

// The device and base AARs declare system permissions and bundle an unrelated networking stack.
// Keep their manifests out of the app and only take the base classes used by the pen reader.
val onyxSupport = configurations.create("onyxSupport") {
    isCanBeConsumed = false
    isTransitive = false
}
val penSupport = tasks.register<Jar>("penSupport") {
    archiveFileName = "onyx-pen-support.jar"
    destinationDirectory = layout.buildDirectory.dir("pen")
    fun penClasses(base: Boolean): Provider<List<FileTree>> {
        val classes = onyxSupport.incoming.artifactView {
            attributes.attribute(ArtifactTypeDefinition.ARTIFACT_TYPE_ATTRIBUTE, "android-classes-jar")
            componentFilter { it is ModuleComponentIdentifier && (it.module == "onyxsdk-base") == base }
        }
        return classes.files.elements.map { files -> files.map { zipTree(it.asFile) } }
    }
    from(penClasses(base = false)) { include("com/onyx/**/*.class") }
    from(penClasses(base = true)) {
        include(
            listOf(
                "data/PenConstant", "data/note/TouchPoint", "data/point/", "rx/SingleThreadScheduler",
                "utils/ClassUtils", "utils/CollectionUtils", "utils/EventBusHolder", "utils/EventBusUtils",
                "utils/MatrixUtils", "utils/RectUtils", "utils/RxTimerUtil", "utils/StringUtils"
            ).map { "com/onyx/android/sdk/$it*.class" }
        )
    }
}

androidComponents {
    onVariants { variant ->
        variant.sources.assets?.addGeneratedSourceDirectory(collectNotices, CollectNotices::output)
        variant.sources.res?.addGeneratedSourceDirectory(collectFonts, CollectFonts::output)
        val jvmNotices = tasks.register<CollectJvmNotices>(
            "collect${variant.name.replaceFirstChar(Char::titlecase)}JvmNotices"
        ) {
            val resolver = dependencies
            val configurations = listOf(variant.runtimeConfiguration, onyxSupport)
            val graphs = configurations.map { it.incoming.resolutionResult }
            val metadataFiles = providers.provider {
                val components = graphs.flatMap { it.allComponents }
                    .map { it.id }.filterIsInstance<ModuleComponentIdentifier>()
                val metadata = resolver.createArtifactResolutionQuery().forComponents(components)
                    .withArtifacts(MavenModule::class.java, MavenPomArtifact::class.java).execute()
                check(metadata.components.size == metadata.resolvedComponents.size) {
                    "Could not resolve dependency license metadata."
                }
                val modules = metadata.resolvedComponents.flatMap { component ->
                    component.getArtifacts(MavenPomArtifact::class.java).map { artifact ->
                        check(artifact is ResolvedArtifactResult) { "Could not read the license of ${component.id}." }
                        artifact.file
                    }
                }
                modules to parentPoms(resolver, modules)
            }
            // Let the classpath carry task dependencies. Only the files go into the configuration cache.
            val artifacts = files(configurations).elements.zip(metadataFiles) { files, (modules, inherited) ->
                Triple(files, modules, inherited)
            }
            archives.from(artifacts.map { it.first })
            poms.set(artifacts.map { it.second })
            parents.set(artifacts.map { it.third })
            rustNotices = layout.buildDirectory.dir("rust-notices")
            additionalNotices = layout.projectDirectory.dir("../notices")
            output = layout.buildDirectory.dir("generated/jvm-notices/${variant.name}")
        }
        variant.sources.assets?.addGeneratedSourceDirectory(jvmNotices, CollectJvmNotices::output)
    }
}

val ktlint: Configuration = configurations.create("ktlint")

dependencies {
    implementation(platform(libs.compose.bom))
    implementation(platform(libs.firebase.bom))
    implementation(libs.firebase.messaging)
    implementation(libs.androidx.camera.camera2)
    implementation(libs.androidx.camera.compose)
    implementation(libs.androidx.camera.lifecycle)
    implementation(libs.zxing.core)
    implementation(libs.androidx.work.runtime)
    implementation(libs.androidx.ink.authoring)
    implementation(libs.androidx.ink.geometry)
    implementation(libs.androidx.ink.strokes)
    implementation(libs.androidx.input.motionprediction)
    implementation(libs.onyx.pen) { isTransitive = false }
    onyxSupport(libs.bundles.onyx.support)
    implementation(files(penSupport))
    implementation(libs.rxandroid)
    implementation(libs.eventbus)
    implementation(libs.hiddenapibypass)
    implementation(libs.compose.ui)
    implementation(libs.compose.foundation)
    implementation(libs.compose.material3)
    implementation(libs.compose.navigation.suite)
    implementation(libs.androidx.navigation3.runtime)
    implementation(libs.androidx.navigation3.ui)
    implementation(libs.androidx.webkit)
    implementation(libs.androidx.core)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.browser)
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.kotlinx.coroutines.play.services)
    implementation(libs.kotlinx.serialization.json)
    implementation(libs.rustls.platform.verifier)

    testImplementation(libs.junit)
    testImplementation(libs.robolectric)
    testImplementation(libs.kotlinx.coroutines.test)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.junit)

    ktlint(libs.ktlint.cli) {
        attributes { attribute(Bundling.BUNDLING_ATTRIBUTE, objects.named(Bundling.EXTERNAL)) }
    }
}

val ktlintSources = files(
    fileTree("src") { include("**/*.kt") },
    "build.gradle.kts",
    "../build.gradle.kts",
    "../settings.gradle.kts"
)

tasks.register<JavaExec>("ktlintCheck") {
    description = "Checks the Kotlin style."
    group = "verification"
    classpath = ktlint
    mainClass = "com.pinterest.ktlint.Main"
    val sources = ktlintSources
    argumentProviders.add(CommandLineArgumentProvider { sources.map { it.path } })
}

tasks.register<JavaExec>("ktlintFormat") {
    description = "Formats the Kotlin sources."
    group = "formatting"
    classpath = ktlint
    mainClass = "com.pinterest.ktlint.Main"
    val sources = ktlintSources
    argumentProviders.add(CommandLineArgumentProvider { listOf("-F") + sources.map { it.path } })
}
