//! Listas de acceso del servidor dedicado: operadores (`ops.json`), lista blanca
//! (`whitelist.json`) y bloqueos de jugador e IP (`banned-players.json`,
//! `banned-ips.json`). Aquí solo el modelo y sus reglas; leer y escribir el JSON es de
//! un adaptador. Port de `ServerOpList`, `UserWhiteList`, `UserBanList` e `IpBanList`.

/// Nivel de permiso de un operador nuevo (`op-permission-level` de vanilla).
pub const DEFAULT_OP_LEVEL: u8 = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameAndId {
    pub uuid: u128,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpEntry {
    pub user: NameAndId,
    pub level: u8,
    pub bypasses_player_limit: bool,
}

/// Un bloqueo (`BanListEntry`): fechas en el formato de vanilla
/// (`yyyy-MM-dd HH:mm:ss Z`), `expires` vacío es para siempre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BanEntry<T> {
    pub target: T,
    pub created: String,
    pub source: String,
    pub expires: Option<String>,
    pub reason: Option<String>,
}

impl<T> BanEntry<T> {
    /// ¿Ha caducado en `now` (segundos Unix)?
    pub fn has_expired(&self, now: i64) -> bool {
        self.expires
            .as_deref()
            .and_then(parse_date)
            .is_some_and(|expires| expires < now)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccessLists {
    pub ops: Vec<OpEntry>,
    pub whitelist: Vec<NameAndId>,
    pub banned_players: Vec<BanEntry<NameAndId>>,
    pub banned_ips: Vec<BanEntry<String>>,
}

impl AccessLists {
    pub fn op(&self, uuid: u128) -> Option<&OpEntry> {
        self.ops.iter().find(|entry| entry.user.uuid == uuid)
    }

    /// Nivel de permiso de un jugador: el de su entrada de operador o 0.
    pub fn permission_level(&self, uuid: u128) -> u8 {
        self.op(uuid).map_or(0, |entry| entry.level)
    }

    /// Hace operador. Devuelve falso si ya lo era.
    pub fn add_op(&mut self, user: NameAndId, level: u8) -> bool {
        if self.op(user.uuid).is_some() {
            return false;
        }
        self.ops.push(OpEntry {
            user,
            level,
            bypasses_player_limit: false,
        });
        true
    }

    pub fn remove_op(&mut self, uuid: u128) -> bool {
        let before = self.ops.len();
        self.ops.retain(|entry| entry.user.uuid != uuid);
        before != self.ops.len()
    }

    pub fn is_whitelisted(&self, uuid: u128, name: &str) -> bool {
        self.whitelist
            .iter()
            .any(|entry| entry.uuid == uuid || entry.name.eq_ignore_ascii_case(name))
    }

    pub fn add_whitelist(&mut self, user: NameAndId) -> bool {
        if self.is_whitelisted(user.uuid, &user.name) {
            return false;
        }
        self.whitelist.push(user);
        true
    }

    pub fn remove_whitelist(&mut self, name: &str) -> Option<NameAndId> {
        let index = self
            .whitelist
            .iter()
            .position(|entry| entry.name.eq_ignore_ascii_case(name))?;
        Some(self.whitelist.remove(index))
    }

    /// Bloqueo vigente de un jugador; los caducados se quitan al consultarlos, como vanilla.
    pub fn player_ban(&mut self, uuid: u128, now: i64) -> Option<&BanEntry<NameAndId>> {
        self.banned_players.retain(|entry| !entry.has_expired(now));
        self.banned_players.iter().find(|entry| entry.target.uuid == uuid)
    }

    pub fn ip_ban(&mut self, ip: &str, now: i64) -> Option<&BanEntry<String>> {
        self.banned_ips.retain(|entry| !entry.has_expired(now));
        self.banned_ips.iter().find(|entry| entry.target == ip)
    }

    pub fn ban_player(&mut self, entry: BanEntry<NameAndId>) -> bool {
        if self
            .banned_players
            .iter()
            .any(|existing| existing.target.uuid == entry.target.uuid)
        {
            return false;
        }
        self.banned_players.push(entry);
        true
    }

    pub fn pardon_player(&mut self, name: &str) -> Option<NameAndId> {
        let index = self
            .banned_players
            .iter()
            .position(|entry| entry.target.name.eq_ignore_ascii_case(name))?;
        Some(self.banned_players.remove(index).target)
    }

    pub fn ban_ip(&mut self, entry: BanEntry<String>) -> bool {
        if self.banned_ips.iter().any(|existing| existing.target == entry.target) {
            return false;
        }
        self.banned_ips.push(entry);
        true
    }

    pub fn pardon_ip(&mut self, ip: &str) -> bool {
        let before = self.banned_ips.len();
        self.banned_ips.retain(|entry| entry.target != ip);
        before != self.banned_ips.len()
    }
}

/// Fecha en el formato de `BanListEntry.DATE_FORMAT`, en UTC.
pub fn format_date(unix_seconds: i64) -> String {
    let days = unix_seconds.div_euclid(86_400);
    let seconds = unix_seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} +0000",
        seconds / 3600,
        (seconds / 60) % 60,
        seconds % 60
    )
}

/// Lee `yyyy-MM-dd HH:mm:ss Z` (zona `+hhmm`/`-hhmm`). `forever` no es una fecha.
pub fn parse_date(text: &str) -> Option<i64> {
    let mut parts = text.split_whitespace();
    let date = parts.next()?;
    let time = parts.next()?;
    let zone = parts.next().unwrap_or("+0000");
    let mut date_parts = date.split('-');
    let year: i64 = date_parts.next()?.parse().ok()?;
    let month: u32 = date_parts.next()?.parse().ok()?;
    let day: u32 = date_parts.next()?.parse().ok()?;
    let mut time_parts = time.split(':');
    let hour: i64 = time_parts.next()?.parse().ok()?;
    let minute: i64 = time_parts.next()?.parse().ok()?;
    let second: i64 = time_parts.next()?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || zone.len() != 5 {
        return None;
    }
    let sign = match &zone[..1] {
        "+" => 1,
        "-" => -1,
        _ => return None,
    };
    let zone_hours: i64 = zone[1..3].parse().ok()?;
    let zone_minutes: i64 = zone[3..5].parse().ok()?;
    let offset = sign * (zone_hours * 3600 + zone_minutes * 60);
    Some(days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second - offset)
}

/// Días desde 1970-01-01 (algoritmo de Howard Hinnant).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let month = i64::from(month);
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(uuid: u128, name: &str) -> NameAndId {
        NameAndId {
            uuid,
            name: name.to_owned(),
        }
    }

    #[test]
    fn dates_use_the_vanilla_format_and_round_trip() {
        assert_eq!(format_date(0), "1970-01-01 00:00:00 +0000");
        let moment = 1_794_830_400; // 2026-11-16 12:00:00 UTC
        assert_eq!(format_date(moment), "2026-11-16 12:00:00 +0000");
        assert_eq!(parse_date("2026-11-16 12:00:00 +0000"), Some(moment));
        assert_eq!(parse_date("2026-11-16 13:00:00 +0100"), Some(moment));
        assert_eq!(parse_date("forever"), None);
    }

    #[test]
    fn ops_whitelist_and_bans_follow_vanilla_rules() {
        let mut lists = AccessLists::default();
        assert!(lists.add_op(user(1, "Steve"), 4));
        assert!(!lists.add_op(user(1, "Steve"), 4));
        assert_eq!(lists.permission_level(1), 4);
        assert_eq!(lists.permission_level(2), 0);
        assert!(lists.remove_op(1));

        assert!(lists.add_whitelist(user(2, "Alex")));
        assert!(lists.is_whitelisted(99, "alex"));
        assert_eq!(lists.remove_whitelist("ALEX"), Some(user(2, "Alex")));

        let ban = BanEntry {
            target: user(3, "Griefer"),
            created: format_date(0),
            source: "Server".to_owned(),
            expires: Some(format_date(100)),
            reason: None,
        };
        assert!(lists.ban_player(ban));
        assert!(lists.player_ban(3, 50).is_some());
        // Caducado: se quita solo.
        assert!(lists.player_ban(3, 200).is_none());
        assert!(lists.banned_players.is_empty());
    }
}
