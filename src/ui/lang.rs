//! English and Korean UI text.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lang {
    #[default]
    En,
    Ko,
}

#[derive(Clone, Copy, Debug)]
pub enum Text {
    NewTab,
    NewTabTitle,
    OmniboxPlaceholder,
    NewTabHint,
    Loading,
    LoadFailed,
    Crashed,
    ReloadHint,
    DefaultProfile,
}

impl Lang {
    pub fn detect() -> Self {
        let wanted = std::env::var("RUNE_LANG")
            .ok()
            .or_else(sys_locale::get_locale)
            .unwrap_or_default();
        if wanted.to_ascii_lowercase().starts_with("ko") {
            Self::Ko
        } else {
            Self::En
        }
    }

    /// Off Windows, Aurea finds fonts by file name.
    pub const fn font_family(self) -> &'static str {
        if cfg!(windows) {
            match self {
                Self::En => "Segoe UI",
                Self::Ko => "Malgun Gothic",
            }
        } else if cfg!(target_os = "macos") {
            match self {
                Self::En => "Helvetica",
                Self::Ko => "AppleSDGothicNeo",
            }
        } else {
            match self {
                Self::En => "DejaVuSans",
                Self::Ko => "NotoSansCJK",
            }
        }
    }

    pub const fn text(self, text: Text) -> &'static str {
        match (self, text) {
            (Self::En, Text::NewTab) => "New tab",
            (Self::Ko, Text::NewTab) => "새 탭",
            (Self::En, Text::NewTabTitle) => "New Tab",
            (Self::Ko, Text::NewTabTitle) => "새 탭",
            (Self::En, Text::OmniboxPlaceholder) => "Search or enter address",
            (Self::Ko, Text::OmniboxPlaceholder) => "검색어 또는 주소 입력",
            (Self::En, Text::NewTabHint) => "Type in the address bar to search or open a site.",
            (Self::Ko, Text::NewTabHint) => "주소창에 입력해 검색하거나 사이트를 여세요.",
            (Self::En, Text::Loading) => "Loading…",
            (Self::Ko, Text::Loading) => "불러오는 중…",
            (Self::En, Text::LoadFailed) => "This page could not be loaded.",
            (Self::Ko, Text::LoadFailed) => "페이지를 불러오지 못했습니다.",
            (Self::En, Text::Crashed) => "This page stopped working.",
            (Self::Ko, Text::Crashed) => "페이지가 응답을 멈췄습니다.",
            (Self::En, Text::ReloadHint) => "Press F5 to try again.",
            (Self::Ko, Text::ReloadHint) => "F5를 눌러 다시 시도하세요.",
            (Self::En, Text::DefaultProfile) => "Default",
            (Self::Ko, Text::DefaultProfile) => "기본",
        }
    }
}
