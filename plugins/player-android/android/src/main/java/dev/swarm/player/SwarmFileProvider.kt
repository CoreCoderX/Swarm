package dev.swarm.player

import androidx.core.content.FileProvider

/**
 * Plugin-scoped [FileProvider] subclass.
 *
 * Declaring a distinct provider class keeps the plugin's provider separate from
 * the unexported FileProvider declared by the Tauri Android template during
 * manifest merging; the two providers serve different path sets and
 * authorities.
 */
class SwarmFileProvider : FileProvider()
