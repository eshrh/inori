use crate::event_handler::Result;
use crate::model::*;
use crate::view::Theme;
use platform_dirs::AppDirs;
use ratatui::style::{Modifier, Style};
use std::error::Error;
use std::fmt;
use std::fs;
use toml::Table;
use toml::Value;
pub mod keybind;
use keybind::{get_message, KeybindMap, KeybindParseError};

pub struct Config {
    pub keybindings: KeybindMap,
    pub theme: Theme,
    pub seek_seconds: i64,
    pub volume_step: i8,
    pub mpd_address: Option<String>,
    pub update_db_on_startup: bool,
    pub screens: Vec<Screen>,
    pub nucleo_prefer_prefix: bool,
    pub status_indicator_enabled: String,
    pub status_indicator_disabled: String,
}

impl Config {
    pub fn default() -> Self {
        Config {
            keybindings: KeybindMap::default(),
            theme: Theme::new(),
            seek_seconds: 5,
            volume_step: 5,
            mpd_address: None,
            update_db_on_startup: false,
            screens: vec![Screen::Library, Screen::Queue],
            nucleo_prefer_prefix: false,
            status_indicator_enabled: "#".into(),
            status_indicator_disabled: "-".into(),
        }
    }

    pub fn try_read_config(mut self) -> Result<Self> {
        let app_dirs = AppDirs::new(Some("inori"), true);
        let config_file_path =
            app_dirs.map(|d| d.config_dir.join("config.toml"));

        if let Some(Ok(contents)) = config_file_path.map(fs::read_to_string) {
            let toml = contents.parse::<Table>()?; //failed to parse toml
            for (key, value) in toml {
                match (key.as_str(), value) {
                    ("keybindings", Value::Table(t)) => {
                        self.read_keybinds(t)?
                    }
                    ("keybindings", other) => {
                        return Err(Box::new(ConfigError::WrongKeyValueType {
                            key,
                            value: other,
                        }));
                    }
                    ("seek_seconds", Value::Integer(k)) => {
                        if k > 0 {
                            self.seek_seconds = k
                        } else {
                            return Err(Box::new(ConfigError::InvalidValue {
                                key,
                                value: Value::Integer(k),
                            }));
                        }
                    }
                    ("seek_seconds", other) => {
                        return Err(Box::new(ConfigError::WrongKeyValueType {
                            key,
                            value: other,
                        }));
                    }
                    ("volume_step", Value::Integer(step @ 1..=100)) => {
                        self.volume_step = step as i8;
                    }
                    ("volume_step", value @ Value::Integer(_)) => {
                        return Err(Box::new(ConfigError::InvalidValue {
                            key,
                            value,
                        }));
                    }
                    ("volume_step", value) => {
                        return Err(Box::new(ConfigError::WrongKeyValueType {
                            key,
                            value,
                        }));
                    }
                    ("theme", Value::Table(t)) => {
                        self.theme = self.theme.apply_theme(t)?
                    }
                    ("theme", other) => {
                        return Err(Box::new(ConfigError::WrongKeyValueType {
                            key,
                            value: other,
                        }));
                    }
                    ("dvorak_keybindings", Value::Boolean(true)) => {
                        self.keybindings = self.keybindings.with_dvorak_style();
                    }
                    ("dvorak_keybindings", Value::Boolean(false)) => {}
                    ("qwerty_keybindings", Value::Boolean(true)) => {
                        self.keybindings = self.keybindings.with_qwerty_style();
                    }
                    ("qwerty_keybindings", Value::Boolean(false)) => {}
                    ("mpd_address", Value::String(addr)) => {
                        self.mpd_address = Some(addr);
                    }
                    ("mpd_address", other) => {
                        return Err(Box::new(ConfigError::WrongKeyValueType {
                            key,
                            value: other,
                        }));
                    }
                    ("update_db_on_startup", Value::Boolean(update)) => {
                        self.update_db_on_startup = update;
                    }
                    ("update_db_on_startup", other) => {
                        return Err(Box::new(ConfigError::WrongKeyValueType {
                            key,
                            value: other,
                        }));
                    }
                    ("screens", Value::Array(screens)) => {
                        self.screens = screens
                            .iter()
                            .map(|v| match v {
                                Value::String(s) => Screen::parse(s)
                                    .ok_or_else(|| {
                                        Box::new(ConfigError::ScreenParse(
                                            s.clone(),
                                        ))
                                            as Box<dyn Error>
                                    }),
                                x => Err(Box::new(
                                    ConfigError::WrongKeyValueType {
                                        key: key.to_owned(),
                                        value: x.to_owned(),
                                    },
                                )
                                    as Box<dyn Error>),
                            })
                            .collect::<Result<Vec<Screen>>>()?;
                    }
                    ("screens", other) => {
                        return Err(Box::new(ConfigError::WrongKeyValueType {
                            key,
                            value: other,
                        }));
                    }
                    ("nucleo_prefer_prefix", Value::Boolean(t)) => {
                        self.nucleo_prefer_prefix = t
                    }
                    ("nucleo_prefer_prefix", other) => {
                        return Err(Box::new(ConfigError::WrongKeyValueType {
                            key,
                            value: other,
                        }));
                    }
                    ("status_indicator_enabled", Value::String(s)) => {
                        self.status_indicator_enabled = s;
                    }
                    ("status_indicator_enabled", other) => {
                        return Err(Box::new(ConfigError::WrongKeyValueType {
                            key,
                            value: other,
                        }));
                    }
                    ("status_indicator_disabled", Value::String(s)) => {
                        self.status_indicator_disabled = s;
                    }
                    ("status_indicator_disabled", other) => {
                        return Err(Box::new(ConfigError::WrongKeyValueType {
                            key,
                            value: other,
                        }));
                    }
                    (unknown, _v) => {
                        return Err(Box::new(ConfigError::UnknownKey(
                            unknown.to_string(),
                        )))
                    }
                }
            }
        }
        Ok(self)
    }

    pub fn read_keybinds(&mut self, t: Table) -> Result<()> {
        for (key, value) in t {
            match (get_message(&key), value) {
                (Some(m), Value::String(s)) => {
                    let keybinds = keybind::parse_keybind(&s).map_err(|e| {
                        Box::new(ConfigError::KeybindParse {
                            command: key.clone(),
                            source: e,
                        }) as Box<dyn Error>
                    })?;
                    self.keybindings.insert(m.clone(), &keybinds);
                }
                (Some(m), Value::Array(a)) => {
                    for v in a {
                        if let Value::String(s) = v {
                            let keybinds =
                                keybind::parse_keybind(&s).map_err(|e| {
                                    Box::new(ConfigError::KeybindParse {
                                        command: key.clone(),
                                        source: e,
                                    })
                                        as Box<dyn Error>
                                })?;
                            self.keybindings.insert(m.clone(), &keybinds);
                        } else {
                            return Err(Box::new(
                                ConfigError::WrongKeyValueType {
                                    key,
                                    value: v,
                                },
                            ));
                        }
                    }
                }
                (Some(_m), other) => {
                    return Err(Box::new(ConfigError::WrongKeyValueType {
                        key,
                        value: other,
                    }))
                }
                (None, _) => {
                    return Err(Box::new(ConfigError::MissingMessage(key)))
                }
            }
        }
        Ok(())
    }
}

fn take_modifier_array(t: &mut Table, key: &str) -> Result<Option<Modifier>> {
    let values = match t.get(key) {
        Some(Value::Array(values)) => values,
        Some(Value::String(_)) | None => return Ok(None),
        Some(value) => {
            return Err(Box::new(ConfigError::WrongKeyValueType {
                key: key.into(),
                value: value.clone(),
            }))
        }
    };

    let mut modifiers = Modifier::empty();
    for value in values {
        let Value::String(name) = value else {
            return Err(Box::new(ConfigError::WrongKeyValueType {
                key: key.into(),
                value: value.clone(),
            }));
        };
        let modifier = Modifier::from_name(name.trim()).ok_or_else(|| {
            ConfigError::InvalidValue {
                key: key.into(),
                value: value.clone(),
            }
        })?;
        modifiers.insert(modifier);
    }
    t.remove(key);
    Ok(Some(modifiers))
}

pub fn deserialize_style(mut t: Table) -> Result<Style> {
    let add_modifier = take_modifier_array(&mut t, "add_modifier")?;
    let sub_modifier = take_modifier_array(&mut t, "sub_modifier")?;
    let mut style: Style = t.try_into()?;
    style.add_modifier = add_modifier.unwrap_or(style.add_modifier);
    style.sub_modifier = sub_modifier.unwrap_or(style.sub_modifier);
    Ok(style)
}

#[derive(Debug)]
pub enum ConfigError {
    MissingMessage(String),
    UnknownThemeOption(String),
    UnknownKey(String),
    WrongKeyValueType {
        key: String,
        value: Value,
    },
    InvalidValue {
        key: String,
        value: Value,
    },
    KeybindParse {
        command: String,
        source: KeybindParseError,
    },
    ScreenParse(String),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::MissingMessage(s) => {
                write!(f, "message {} does not exist", s)
            }
            ConfigError::UnknownThemeOption(s) => {
                write!(f, "theme option {} not found", s)
            }
            ConfigError::UnknownKey(s) => {
                write!(f, "unknown config key {}", s)
            }
            ConfigError::WrongKeyValueType { key, value } => {
                write!(f, "config key {} has wrong type: {}", key, value)
            }
            ConfigError::InvalidValue { key, value } => {
                write!(f, "config key {} has invalid value: {}", key, value)
            }
            ConfigError::KeybindParse { command, source } => {
                write!(f, "failed to parse keybind {}: {}", command, source)
            }
            ConfigError::ScreenParse(s) => {
                write!(f, "unknown screen: {}", s)
            }
        }
    }
}

impl Error for ConfigError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            ConfigError::KeybindParse { source, .. } => Some(source),
            _ => None,
        }
    }
}

#[cfg(test)]
mod style_tests {
    use super::*;

    #[test]
    fn modifier_arrays_parse_for_both_fields() {
        let source = "
            fg = '#ffffff'
            add_modifier = ['BOLD', 'ITALIC']
            sub_modifier = ['DIM']
        ";
        let table: Table = toml::from_str(source).unwrap();
        let style = deserialize_style(table).unwrap();
        assert_eq!(style.add_modifier, Modifier::BOLD | Modifier::ITALIC);
        assert_eq!(style.sub_modifier, Modifier::DIM);
    }

    #[test]
    fn missing_and_empty_modifiers_default_to_empty() {
        for source in ["fg = '#ffffff'", "add_modifier = []\nsub_modifier = []"]
        {
            let table: Table = toml::from_str(source).unwrap();
            let style = deserialize_style(table).unwrap();
            assert!(style.add_modifier.is_empty());
            assert!(style.sub_modifier.is_empty());
        }
    }

    #[test]
    fn modifier_strings_still_parse() {
        let source = "add_modifier = 'BOLD | ITALIC'\nsub_modifier = 'DIM'";
        let table: Table = toml::from_str(source).unwrap();
        let style = deserialize_style(table).unwrap();
        assert_eq!(style.add_modifier, Modifier::BOLD | Modifier::ITALIC);
        assert_eq!(style.sub_modifier, Modifier::DIM);
    }

    #[test]
    fn modifier_array_errors_identify_the_field_and_value() {
        let table: Table =
            toml::from_str("add_modifier = ['BOLD', 42]").unwrap();
        let error = deserialize_style(table).unwrap_err();
        assert_eq!(
            error.to_string(),
            "config key add_modifier has wrong type: 42"
        );

        let table: Table =
            toml::from_str("sub_modifier = ['UNKNOWN']").unwrap();
        let error = deserialize_style(table).unwrap_err();
        assert_eq!(
            error.to_string(),
            "config key sub_modifier has invalid value: \"UNKNOWN\""
        );
    }
}
