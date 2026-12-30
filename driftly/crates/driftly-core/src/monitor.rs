use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Monitor {
    pub output: String,
    pub mode: String,
    pub position: [i32; 2],
    pub scale: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<String>,
}

impl Monitor {
    pub fn line(&self) -> String {
        let scale = (self.scale * 1000.0).round() / 1000.0;
        let transform = self
            .transform
            .as_ref()
            .map(|transform| format!(", transform = \"{transform}\""))
            .unwrap_or_default();
        format!(
            "dl.monitor({{ output = \"{}\", mode = \"{}\", position = \"{}x{}\", scale = {scale}{transform} }})",
            self.output, self.mode, self.position[0], self.position[1]
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_monitor_prints_as_one_line_of_the_lua_config() {
        let laptop = Monitor {
            output: "eDP-1".into(),
            mode: "preferred".into(),
            position: [0, 0],
            scale: 1.5,
            transform: None,
        };
        assert_eq!(
            laptop.line(),
            "dl.monitor({ output = \"eDP-1\", mode = \"preferred\", position = \"0x0\", scale = 1.5 })"
        );
        let turned = Monitor {
            output: "DP-2".into(),
            mode: "2560x1440@144".into(),
            position: [1920, -200],
            scale: 4.0 / 3.0,
            transform: Some("90".into()),
        };
        assert_eq!(
            turned.line(),
            "dl.monitor({ output = \"DP-2\", mode = \"2560x1440@144\", position = \"1920x-200\", scale = 1.333, transform = \"90\" })"
        );
    }
}
