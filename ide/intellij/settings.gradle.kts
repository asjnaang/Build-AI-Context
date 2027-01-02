pluginManagement {
    repositories {
        mavenCentral()
        gradlePluginPortal()
    }
}

rootProject.name = "build-ai-context-intellij"
include("engine", "client", "plugin")
