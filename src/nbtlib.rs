use std::collections::HashMap;
use data::{registries, tags};
use crate::versions::Version;

pub fn get_registries(version: Version) -> HashMap<String, HashMap<String, Vec<u8>>> {
    match version {
        Version::Java26_2 => registries!("26.2"),
        Version::Java26_3 => registries!("26.3"),
    }
}

pub fn get_tags(version: Version) -> HashMap<String, HashMap<String, Vec<i32>>> {
    match version {
        Version::Java26_2 => tags!("26.2"),
        Version::Java26_3 => tags!("26.3"),
    }
}
