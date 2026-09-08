pub mod config;
pub mod query;
pub mod tracking;
pub mod utils;

pub use config::{
    ExcludeMatcher, GlobalConfig, ProjectConfig, expand_tilde, get_global_config_path, is_excluded,
};
pub use query::{ProjectFilter, QueryMatch, QueryOptions, query_projects};
pub use tracking::{
    JsonProjectStore, ProjectId, ProjectList, TrackedProject, default_project_store,
    format_registry_json, get_project_list_path, load_project_list, load_project_list_readonly,
    normalize_key, parse_registry_json, save_project_list,
};
pub use utils::format_time_ago;
