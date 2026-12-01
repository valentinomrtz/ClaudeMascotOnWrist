pub mod capture; // captura de status line (stdin de Claude Code -> usage.json)
pub mod statusline_config; // encadenado, install y uninstall en settings.json

#[cfg(test)]
mod tests {
    #[test]
    fn trivial() {
        assert_eq!(2 + 2, 4);
    }
}
