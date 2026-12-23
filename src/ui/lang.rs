//! English and Korean UI text.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lang {
    #[default]
    En,
    Ko,
}

#[derive(Clone, Copy, Debug)]
pub enum Text {
    FindPlaceholder,
    ShowSiteIcons,
    TipBack,
    TipForward,
    TipReload,
    TipStop,
    TipNewTab,
    TipNewWorkspace,
    TipProfile,
    TipSidebar,
    TipResetZoom,
    ThemeGroup,
    ThemeSystem,
    ThemeLight,
    ThemeDark,
    FindNoMatches,
    ZoomReset,
    MenuOpenLinkNewTab,
    MenuOpenLinkBackground,
    MenuCopyLink,
    MenuBack,
    MenuForward,
    MenuReload,
    MenuResetZoom,
    NewTab,
    NewTabTitle,
    OmniboxPlaceholder,
    NewTabHint,
    Loading,
    LoadFailed,
    Crashed,
    ReloadHint,
    ErrorAdvice,
    SuggestTab,
    SuggestSearch,
    ButtonReload,
    ButtonBack,
    ButtonDetails,
    DefaultProfile,
    PinTab,
    UnpinTab,
    /// `{}` is a workspace name.
    MoveTo,
    CloseTab,
    CloseWorkspaceAndTabs,
    CloseWorkspaceKeepTabs,
    /// `{}` is the workspace's number.
    WorkspaceNumber,
    Private,
    NewProfile,
    NewPrivateWindow,
    /// `{}` is the profile's number.
    ProfileNumber,
    CelerisTestWindow,
    CelerisTest,
    Console,
    NoConsoleMessages,
    NotSecure,
    RenameWorkspace,
    RenameProfile,
    WorkspaceName,
    ProfileName,
    Downloads,
    Downloading,
    DownloadFailed,
    OpenFile,
    ShowInFolder,
    RemoveFromList,
}

impl Lang {
    pub fn detect() -> Self {
        let wanted = std::env::var("RUNE_LANG")
            .ok()
            .or_else(aurea::locale::locale)
            .unwrap_or_default();
        if wanted.to_ascii_lowercase().starts_with("ko") {
            Self::Ko
        } else {
            Self::En
        }
    }

    /// The BCP 47 tag of this language, for the engine's own strings.
    pub const fn tag(self) -> &'static str {
        match self {
            Self::En => "en-US",
            Self::Ko => "ko-KR",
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
            (Self::En, Text::FindPlaceholder) => "Find in page",
            (Self::Ko, Text::FindPlaceholder) => "페이지에서 찾기",
            (Self::En, Text::ShowSiteIcons) => "Show site icons",
            (Self::En, Text::TipBack) => "Back",
            (Self::Ko, Text::TipBack) => "뒤로",
            (Self::En, Text::TipForward) => "Forward",
            (Self::Ko, Text::TipForward) => "앞으로",
            (Self::En, Text::TipReload) => "Reload",
            (Self::Ko, Text::TipReload) => "새로 고침",
            (Self::En, Text::TipStop) => "Stop loading",
            (Self::Ko, Text::TipStop) => "로딩 중지",
            (Self::En, Text::TipNewTab) => "New tab",
            (Self::Ko, Text::TipNewTab) => "새 탭",
            (Self::En, Text::TipNewWorkspace) => "New workspace",
            (Self::Ko, Text::TipNewWorkspace) => "새 작업공간",
            (Self::En, Text::TipProfile) => "Profile",
            (Self::En, Text::TipSidebar) => "Sidebar",
            (Self::Ko, Text::TipSidebar) => "사이드바",
            (Self::Ko, Text::TipProfile) => "프로필",
            (Self::En, Text::TipResetZoom) => "Reset zoom",
            (Self::Ko, Text::TipResetZoom) => "배율 초기화",
            (Self::Ko, Text::ThemeSystem) => "시스템",
            (Self::En, Text::ThemeSystem) => "System",
            (Self::Ko, Text::ThemeGroup) => "테마",
            (Self::En, Text::ThemeGroup) => "Theme",
            (Self::Ko, Text::ThemeLight) => "밝게",
            (Self::En, Text::ThemeLight) => "Light",
            (Self::Ko, Text::ThemeDark) => "어둡게",
            (Self::En, Text::ThemeDark) => "Dark",
            (Self::Ko, Text::ShowSiteIcons) => "사이트 아이콘 표시",
            (Self::En, Text::FindNoMatches) => "No matches",
            (Self::Ko, Text::FindNoMatches) => "일치 없음",
            (Self::En, Text::MenuOpenLinkNewTab) => "Open link in new tab",
            (Self::Ko, Text::MenuOpenLinkNewTab) => "새 탭에서 링크 열기",
            (Self::En, Text::MenuOpenLinkBackground) => "Open link in background tab",
            (Self::Ko, Text::MenuOpenLinkBackground) => "백그라운드 탭에서 링크 열기",
            (Self::En, Text::MenuCopyLink) => "Copy link address",
            (Self::Ko, Text::MenuCopyLink) => "링크 주소 복사",
            (Self::En, Text::MenuBack) => "Back",
            (Self::Ko, Text::MenuBack) => "뒤로",
            (Self::En, Text::MenuForward) => "Forward",
            (Self::Ko, Text::MenuForward) => "앞으로",
            (Self::En, Text::MenuReload) => "Reload",
            (Self::Ko, Text::MenuReload) => "새로 고침",
            (Self::En, Text::MenuResetZoom) => "Reset zoom",
            (Self::Ko, Text::MenuResetZoom) => "확대/축소 초기화",
            (Self::En, Text::ZoomReset) => "Click to reset zoom",
            (Self::Ko, Text::ZoomReset) => "클릭하여 확대/축소 초기화",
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
            (Self::En, Text::SuggestTab) => "Open tab",
            (Self::Ko, Text::SuggestTab) => "열린 탭",
            (Self::En, Text::SuggestSearch) => "Search",
            (Self::Ko, Text::SuggestSearch) => "검색",
            (Self::En, Text::ErrorAdvice) => "Check the address and your connection, then try again.",
            (Self::Ko, Text::ErrorAdvice) => "주소와 인터넷 연결을 확인한 뒤 다시 시도하세요.",
            (Self::En, Text::ButtonReload) => "Reload",
            (Self::Ko, Text::ButtonReload) => "새로 고침",
            (Self::En, Text::ButtonBack) => "Go back",
            (Self::Ko, Text::ButtonBack) => "뒤로 가기",
            (Self::En, Text::ButtonDetails) => "Details",
            (Self::Ko, Text::ButtonDetails) => "자세히",
            (Self::En, Text::ReloadHint) => "Press F5 to try again.",
            (Self::Ko, Text::ReloadHint) => "F5를 눌러 다시 시도하세요.",
            (Self::En, Text::DefaultProfile) => "Default",
            (Self::Ko, Text::DefaultProfile) => "기본",
            (Self::En, Text::PinTab) => "Pin tab",
            (Self::Ko, Text::PinTab) => "탭 고정",
            (Self::En, Text::UnpinTab) => "Unpin tab",
            (Self::Ko, Text::UnpinTab) => "탭 고정 해제",
            (Self::En, Text::MoveTo) => "Move to {}",
            (Self::Ko, Text::MoveTo) => "{}(으)로 이동",
            (Self::En, Text::CloseTab) => "Close tab",
            (Self::Ko, Text::CloseTab) => "탭 닫기",
            (Self::En, Text::CloseWorkspaceAndTabs) => "Close workspace and its tabs",
            (Self::Ko, Text::CloseWorkspaceAndTabs) => "작업 공간과 탭 닫기",
            (Self::En, Text::CloseWorkspaceKeepTabs) => "Close workspace, keep tabs",
            (Self::Ko, Text::CloseWorkspaceKeepTabs) => "작업 공간 닫기, 탭은 유지",
            (Self::En, Text::WorkspaceNumber) => "Workspace {}",
            (Self::Ko, Text::WorkspaceNumber) => "작업 공간 {}",
            (Self::En, Text::Private) => "Private",
            (Self::Ko, Text::Private) => "사생활 보호",
            (Self::En, Text::NewProfile) => "New profile",
            (Self::Ko, Text::NewProfile) => "새 프로필",
            (Self::En, Text::NewPrivateWindow) => "New private window",
            (Self::Ko, Text::NewPrivateWindow) => "새 사생활 보호 창",
            (Self::En, Text::ProfileNumber) => "Profile {}",
            (Self::Ko, Text::ProfileNumber) => "프로필 {}",
            (Self::En, Text::CelerisTestWindow) => "Celeris test window",
            (Self::Ko, Text::CelerisTestWindow) => "Celeris 테스트 창",
            (Self::En, Text::CelerisTest) => "Celeris (test)",
            (Self::Ko, Text::CelerisTest) => "Celeris (테스트)",
            (Self::En, Text::Console) => "Console",
            (Self::Ko, Text::Console) => "콘솔",
            (Self::En, Text::NoConsoleMessages) => "No messages from this page.",
            (Self::Ko, Text::NoConsoleMessages) => "이 페이지의 메시지가 없습니다.",
            (Self::En, Text::NotSecure) => "Not secure",
            (Self::Ko, Text::NotSecure) => "주의 요함",
            (Self::En, Text::RenameWorkspace) => "Rename workspace",
            (Self::Ko, Text::RenameWorkspace) => "작업 공간 이름 바꾸기",
            (Self::En, Text::RenameProfile) => "Rename profile",
            (Self::Ko, Text::RenameProfile) => "프로필 이름 바꾸기",
            (Self::En, Text::WorkspaceName) => "Workspace name",
            (Self::Ko, Text::WorkspaceName) => "작업 공간 이름",
            (Self::En, Text::ProfileName) => "Profile name",
            (Self::Ko, Text::ProfileName) => "프로필 이름",
            (Self::En, Text::Downloads) => "Downloads",
            (Self::Ko, Text::Downloads) => "다운로드",
            (Self::En, Text::Downloading) => "Downloading…",
            (Self::Ko, Text::Downloading) => "받는 중…",
            (Self::En, Text::DownloadFailed) => "Failed",
            (Self::Ko, Text::DownloadFailed) => "실패",
            (Self::En, Text::OpenFile) => "Open",
            (Self::Ko, Text::OpenFile) => "열기",
            (Self::En, Text::ShowInFolder) => "Show in folder",
            (Self::Ko, Text::ShowInFolder) => "폴더에서 보기",
            (Self::En, Text::RemoveFromList) => "Remove from list",
            (Self::Ko, Text::RemoveFromList) => "목록에서 지우기",
        }
    }
}
