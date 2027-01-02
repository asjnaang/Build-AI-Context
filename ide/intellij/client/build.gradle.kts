plugins {
    kotlin("jvm")
}

repositories {
    mavenCentral()
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_21)
    }
}

java {
    sourceCompatibility = JavaVersion.VERSION_21
    targetCompatibility = JavaVersion.VERSION_21
}

// The protocol types are generated once for every client, see ide/protocol.
sourceSets.main {
    kotlin.srcDir(rootProject.projectDir.resolve("../protocol/generated"))
}

dependencies {
    implementation(kotlin("stdlib"))
    // The IDE brings its own Gson; a second copy in the plugin can clash with it. The generated types carry
    // serialization annotations that nothing reads at run time.
    compileOnly("com.google.code.gson:gson:2.11.0")
    compileOnly("org.jetbrains.kotlinx:kotlinx-serialization-core:1.7.3")
    testImplementation(kotlin("stdlib"))
    testImplementation(project(":engine"))
    testImplementation("com.google.code.gson:gson:2.11.0")
    testImplementation("org.junit.jupiter:junit-jupiter:6.1.3")
    testRuntimeOnly("org.junit.platform:junit-platform-launcher")
}

// The engine under test: BAIC_ENGINE, or the newest local cargo build.
val engineProgram: String? = providers.environmentVariable("BAIC_ENGINE").orNull
    ?: listOf("release", "debug")
        .flatMap { mode -> listOf("baic", "baic.exe").map { rootProject.projectDir.resolve("../../target/$mode/$it") } }
        .firstOrNull { it.exists() }?.absolutePath

tasks.test {
    useJUnitPlatform()
    inputs.dir(rootProject.projectDir.resolve("../testdata"))
    engineProgram?.let { inputs.file(it) }
    systemProperty("baic.testdata", rootProject.projectDir.resolve("../testdata").absolutePath)
    systemProperty("baic.policy", rootProject.projectDir.resolve("../policy/policy.json").absolutePath)
    systemProperty("baic.engine", engineProgram.orEmpty())
}
