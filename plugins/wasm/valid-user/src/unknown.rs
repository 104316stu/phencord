//! The words Discord writes for somebody it does not know.

#![forbid(unsafe_code)]

/// What Discord 2.0.102043 writes behind the `@`, in all of its languages.
const UNKNOWN_USER: &[&str] = &[
   "unknown-user",
   "bilinmeyen-kullanıcı",
   "ismeretlen-felhasználó",
   "neznámý-uživatel",
   "nežinomas-naudotojas",
   "nepoznati-korisnik",
   "nieznany-użytkownik",
   "người-dùng-không-xác-định",
   "okänd-användare",
   "onbekende-gebruiker",
   "tuntematon-käyttäjä",
   "ukendt-bruger",
   "ukjent-bruker",
   "unbekannter-Benutzer",
   "usuario-desconocido",
   "usuário-desconhecido",
   "utente-sconosciuto",
   "utilisateur-inconnu",
   "utilizator-necunoscut",
   "άγνωστος-χρήστης",
   "неизвестен-потребител",
   "неизвестный-пользователь",
   "невідомий-користувач",
   "अनजान-यूज़र",
   "ไม่ทราบ-ผู้ใช้",
   "不明なユーザー",
   "未知用户",
   "未知使用者",
   "알수없는-사용자",
];

/// Whether `text` is a mention of somebody Discord does not know.
pub fn is_unknown_user(text: &str) -> bool {
   text
      .strip_prefix('@')
      .is_some_and(|name| UNKNOWN_USER.contains(&name))
}
