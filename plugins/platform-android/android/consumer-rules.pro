# Tauri registers the plugin and its commands by class name through JNI and
# reflection, so release shrinking must keep the plugin package intact.
-keep class dev.swarm.platform.** { *; }
