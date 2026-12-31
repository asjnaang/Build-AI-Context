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

dependencies {
    implementation(kotlin("stdlib"))
    testImplementation(kotlin("stdlib"))
    testImplementation("org.junit.jupiter:junit-jupiter:6.1.3")
    testRuntimeOnly("org.junit.platform:junit-platform-launcher")
}

tasks.processResources {
    from(rootProject.projectDir.resolve("../policy")) {
        include("policy.json")
    }
    from(rootProject.projectDir.resolve("../../prompts")) {
        include("baic_prompt_text.md")
        include("baic_prompt_gzip.md")
        include("baic_prompt_parts.md")
    }
}

tasks.test {
    useJUnitPlatform()
    // Shared with the other engines: a change there must rerun these tests.
    inputs.dir(rootProject.projectDir.resolve("../testdata"))
    systemProperty("baic.testdata", rootProject.projectDir.resolve("../testdata").absolutePath)
    systemProperty("baic.policy", rootProject.projectDir.resolve("../policy/policy.json").absolutePath)
}
