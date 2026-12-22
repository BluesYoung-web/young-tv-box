plugins {
    java
    application
}

java {
    toolchain { languageVersion.set(JavaLanguageVersion.of(17)) }
}

repositories {
    mavenCentral()
}

dependencies {
    implementation("com.google.code.gson:gson:2.11.0")
    implementation("com.squareup.okhttp3:okhttp:4.12.0")
    implementation("org.jsoup:jsoup:1.18.3")
    implementation("com.vaadin.external.google:android-json:0.0.20131108.vaadin1")
    implementation("de.femtopedia.dex2jar:dex-translator:2.4.28")
    implementation("org.bouncycastle:bcprov-jdk18on:1.78.1")
    testImplementation("junit:junit:4.13.2")
}

application {
    mainClass.set("box.youngtv.host.Main")
}

tasks.withType<JavaCompile> {
    options.encoding = "UTF-8"
}

tasks.register<JavaExec>("spiderProbe") {
    classpath = sourceSets["main"].runtimeClasspath
    mainClass.set("box.youngtv.host.SpiderProbe")
}
