#[derive(Debug, Clone, Copy, PartialEq, Eq, Ord, PartialOrd)]
pub enum Version {
    Java26_2,
    Java26_3
}

impl Version {
    pub const fn protocol(self) -> i32 {
        match self {
            Self::Java26_2 => 776,
            Self::Java26_3 => 777,
        }
    }
    pub const fn version(self) -> &'static str {
        match self {
            Self::Java26_2 => "26.2",
            Self::Java26_3 => "26.3"
        }
    }
    pub const fn login_start_id(self) -> i32 {
        match self {
            Self::Java26_2 => 0x00,
            Self::Java26_3 => 0x00,
        }
    }
    pub const fn login_success_id(self) -> i32 {
        match self {
            Self::Java26_2 => 0x02,
            Self::Java26_3 => 0x02,
        }
    }
}

impl From<&str> for Version {
    fn from(s: &str) -> Self {
        match s {
            "26.2" => Self::Java26_2,
            "26.3" => Self::Java26_3,
            _ => panic!("Unknown version: {}", s)
        }
    }
}

impl From<i32> for Version {
    fn from(i: i32) -> Self {
        match i {
            776 => Self::Java26_2,
            777 => Self::Java26_3,
            _ => panic!("Unknown version: {}", i)
        }
    }
}