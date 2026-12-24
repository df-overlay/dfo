use crate::AppResult;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureKind {
    Network,
    InvalidFile,
    InvalidData,
    Incompatible,
    AppRequired,
    SaveApp,
}

impl FailureKind {
    pub fn message(self) -> &'static str {
        match self {
            Self::Network => "서버에 연결할 수 없습니다.",
            Self::InvalidFile => "올바르지 않은 파일입니다.",
            Self::InvalidData => "올바르지 않은 데이터입니다.",
            Self::Incompatible => "해당 데이터는 호환되지 않습니다.",
            Self::AppRequired => "이 데이터를 사용하려면 앱을 업데이트하세요.",
            Self::SaveApp => "앱 실행파일을 저장하지 못했습니다.",
        }
    }
    pub(crate) fn wrap(
        self,
        error: Box<dyn std::error::Error + Send + Sync>,
    ) -> Box<dyn std::error::Error + Send + Sync> {
        if error.is::<UpdateFailure>() || error.is::<crate::download::Canceled>() {
            error
        } else {
            Box::new(UpdateFailure {
                kind: self,
                detail: error,
            })
        }
    }
    pub(crate) fn result<T>(self, result: AppResult<T>) -> AppResult<T> {
        result.map_err(|error| self.wrap(error))
    }
}

#[derive(Debug)]
pub struct UpdateFailure {
    pub kind: FailureKind,
    detail: Box<dyn std::error::Error + Send + Sync>,
}
impl std::fmt::Display for UpdateFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.kind.message(), self.detail)
    }
}
impl std::error::Error for UpdateFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.detail.as_ref())
    }
}
