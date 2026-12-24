use crate::AppResult;
use df_format::package::Trust;

pub(crate) fn embedded_trust() -> AppResult<Trust> {
    let public = include_bytes!(concat!(env!("OUT_DIR"), "/signing.pub"));
    let content_id = include_bytes!(concat!(env!("OUT_DIR"), "/content.id"));
    let missing = "이 실행 파일에 배포 검증 키가 없습니다. 배포 키를 넣어 다시 빌드하세요.";
    Ok(Trust {
        public: public.as_slice().try_into().map_err(|_| missing)?,
        content_id: content_id.as_slice().try_into().map_err(|_| missing)?,
    })
}

pub(crate) fn embedded_content_key() -> AppResult<&'static [u8; 32]> {
    let key = include_bytes!(concat!(env!("OUT_DIR"), "/content.key"));
    key.as_slice()
        .try_into()
        .map_err(|_| "이 실행 파일에 번역 묶음 복호화 키가 없습니다.".into())
}
