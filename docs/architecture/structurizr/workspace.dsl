// C4 System Context of flagme-host: second view of 00-system-context.d2 (ADR 0020).
// Sources: README.md, crates/host/src/main.rs (subcommands), crates/host/src/server.rs (routes),
// plugins/reversegeo (Nominatim fallback), plugins/weather-enrich (Open-Meteo), ADR 0007.
workspace "wasm_geo-host" "C4 System Context of flagme-host" {

    !identifiers hierarchical

    model {
        user = person "User" "Runs the CLI on the host node: process, stream, watch, search, similar, serve, reprocess, kv clear."
        client = person "Browser / API client" "Browses the photo map and queries the REST / GeoJSON API."

        system = softwareSystem "flagme-host" "Organises and enriches photos by time and place; host binary plus 12 sandboxed Wasm plugins." {
            tags "InScope"
        }

        importFolder = softwareSystem "Import folder" "File system folder that receives new photos." {
            tags "Store"
        }
        library = softwareSystem "Target library" "File system tree year/month/country/city." {
            tags "Store"
        }
        mediaDb = softwareSystem "media.db" "Local SQLite database with FTS5 (embedded, rusqlite)." {
            tags "Store"
        }
        nominatim = softwareSystem "Nominatim (OSM)" "Reverse geocoding; used only when the offline gazetteer has no match." {
            tags "External"
        }
        openMeteo = softwareSystem "Open-Meteo Archive" "Historical weather data." {
            tags "External"
        }

        user -> system "Runs commands" "CLI"
        client -> system "Queries photos, map markers and search" "HTTP, JSON / GeoJSON"
        importFolder -> system "Delivers new files" "notify"
        system -> library "Files photos by time and place" "File system"
        system -> mediaDb "Reads and writes documents" "SQL"
        system -> nominatim "Falls back to for place names" "HTTPS, http grant" "Fallback"
        system -> openMeteo "Fetches weather" "HTTPS, http grant"
    }

    views {
        systemContext system "SystemContext" "System Context – flagme-host" {
            include *
            autolayout lr
        }

        styles {
            element "Element" {
                color "#0B2A5B"
                stroke "#2563EB"
                background "#EAF2FF"
            }
            element "Person" {
                shape Person
                background "#F8FAFC"
                stroke "#334155"
                color "#0F172A"
            }
            element "InScope" {
                background "#2563EB"
                color "#FFFFFF"
                stroke "#1D4ED8"
            }
            element "Store" {
                shape Cylinder
                background "#FFF4E5"
                stroke "#C2410C"
                color "#4A2508"
            }
            element "External" {
                background "#F3F4F6"
                stroke "#6B7280"
                color "#111827"
                border Dashed
            }
            relationship "Fallback" {
                color "#B91C1C"
                style Dashed
            }
        }
    }
}
