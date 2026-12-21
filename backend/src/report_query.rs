//! Report dimensions and filters shared by the MCP analytics tools.
//!
//! Every dimension maps to a fixed SQL expression; user input only ever chooses among them and
//! supplies bound parameter values, never SQL text.
use serde_json::Value;

/// A dimension of an event report: a name agents use and the SQL that computes its value from
/// an `events` row.
#[derive(Debug, PartialEq, Eq)]
pub struct Dimension {
    pub name: &'static str,
    pub sql: &'static str,
    /// A time bucket: reports list it in time order rather than by size.
    pub time: bool,
}

/// Rows a time series may return: every hour of the longest (366-day) range.
pub const MAX_TIME_ROWS: i64 = 367 * 25;

/// Whether an event's referrer is the site itself: its host is one of the internal hosts
/// bound as $5 (see `internal_referrer_hosts`), or a subdomain of one.
macro_rules! internal_referrer {
    () => {
        internal_referrer!("$5")
    };
    ($hosts:literal) => {
        concat!(
            "EXISTS(SELECT 1 FROM unnest(",
            $hosts,
            "::text[]) internal(host)
           WHERE rtrim(lower(referrer_host),'.')=internal.host
              OR right(rtrim(lower(referrer_host),'.'),length(internal.host)+1)='.'||internal.host)"
        )
    };
}

/// The referring host, `(internal)` for navigation within the site, or `(direct)`.
pub const REFERRER_SQL: &str = concat!(
    "CASE WHEN referrer_host IS NULL THEN '(direct)' WHEN ",
    internal_referrer!(),
    " THEN '(internal)' ELSE referrer_host END"
);

/// The UTM source, else the referrer as in [`REFERRER_SQL`].
pub const SOURCE_SQL: &str = concat!(
    "COALESCE(utm_source,CASE WHEN referrer_host IS NULL THEN '(direct)' WHEN ",
    internal_referrer!(),
    " THEN '(internal)' ELSE referrer_host END)"
);

// Channel and platform patterns (PostgreSQL regular expressions over lowercased values).
macro_rules! ai_hosts {
    () => {
        r"'^(www\.)?(chatgpt\.com|chat\.openai\.com|perplexity\.ai|claude\.ai|gemini\.google\.com|bard\.google\.com|copilot\.microsoft\.com|you\.com|phind\.com|poe\.com|chat\.deepseek\.com|grok\.com|meta\.ai|chat\.mistral\.ai)$'"
    };
}
macro_rules! ai_sources {
    () => {
        r"'^(chatgpt(\.com)?|openai|perplexity(\.ai)?|claude(\.ai)?|gemini|copilot|deepseek|grok)$'"
    };
}
macro_rules! search_hosts {
    () => {
        r"'^(www\.)?google\.(com|[a-z]{2}|co\.[a-z]{2}|com\.[a-z]{2})$|^(www\.)?bing\.com$|^(www\.)?yandex\.(ru|com|[a-z]{2})$|^(www\.|m\.)?baidu\.com$|^(search\.)?naver\.com$|^(www\.|html\.|lite\.)?duckduckgo\.com$|^(www\.)?(ecosia\.org|startpage\.com|kagi\.com|qwant\.com|seznam\.cz)$|^(search\.yahoo|search\.brave|(www\.)?yahoo)\.com$'"
    };
}
macro_rules! search_sources {
    () => {
        r"'^(google|bing|duckduckgo|ddg|yahoo|ecosia|brave|yandex|baidu|startpage|kagi|qwant|naver)(\.(com|org|ru))?$'"
    };
}
macro_rules! social_hosts {
    () => {
        r"'(^|\.)(facebook\.com|fb\.com|instagram\.com|t\.co|twitter\.com|x\.com|linkedin\.com|lnkd\.in|reddit\.com|youtube\.com|youtu\.be|pinterest\.(com|[a-z]{2}|co\.[a-z]{2}|com\.[a-z]{2})|tiktok\.com|threads\.net|bsky\.app|mastodon\.social|news\.ycombinator\.com|quora\.com|tumblr\.com|vk\.com|weibo\.com|discord\.com|t\.me|whatsapp\.com)$'"
    };
}
macro_rules! social_sources {
    () => {
        r"'^(facebook|fb|meta|instagram|ig|twitter|x|linkedin|reddit|youtube|pinterest|tiktok|threads|bluesky|bsky|mastodon|hackernews|hn|quora|discord|telegram|whatsapp)(\.(com|net|app|in|social))?$'"
    };
}
macro_rules! email_hosts {
    () => {
        r"'^(mail\.google\.com|outlook\.(live|office|office365)\.com|mail\.yahoo\.com|mail\.proton\.me)$'"
    };
}

/// The marketing channel of an event, from its UTM source and medium and its referrer: Internal
/// (a referral from the site itself, see `internal_referrer!`), AI Assistants, Paid Search, Paid
/// Social, Paid Other, Email, Organic Search, Organic Social, Direct, Other Campaign (UTM tags
/// without a recognisable source) or Referral.
macro_rules! channel_sql {
    ($hosts:literal) => {
        concat!(
    "CASE",
    " WHEN utm_source IS NULL AND utm_medium IS NULL AND utm_campaign IS NULL AND utm_content IS NULL AND utm_term IS NULL AND referrer_host IS NOT NULL AND ",
    internal_referrer!($hosts),
    " THEN 'Internal'",
    " WHEN lower(COALESCE(utm_source,'')) ~ ",
    ai_sources!(),
    " OR lower(COALESCE(utm_source,'')) ~ ",
    ai_hosts!(),
    " OR lower(COALESCE(referrer_host,'')) ~ ",
    ai_hosts!(),
    " THEN 'AI Assistants'",
    " WHEN lower(COALESCE(utm_medium,'')) ~ '^(cpc|ppc|cpm|cpv|cpa|paid|paid[_ -]?(search|social|media)|paidsearch|paidsocial|display|banner|retargeting|ads?)$' THEN CASE",
    // A recognisable campaign source decides; the referrer is the fallback.
    " WHEN lower(COALESCE(utm_source,'')) ~ ",
    search_sources!(),
    " OR lower(COALESCE(utm_source,'')) ~ ",
    search_hosts!(),
    " THEN 'Paid Search'",
    " WHEN lower(COALESCE(utm_source,'')) ~ ",
    social_sources!(),
    " OR lower(COALESCE(utm_source,'')) ~ ",
    social_hosts!(),
    " THEN 'Paid Social'",
    " WHEN lower(COALESCE(referrer_host,'')) ~ ",
    search_hosts!(),
    " THEN 'Paid Search'",
    " WHEN lower(COALESCE(referrer_host,'')) ~ ",
    social_hosts!(),
    " THEN 'Paid Social' ELSE 'Paid Other' END",
    " WHEN lower(COALESCE(utm_medium,'')) ~ '^(e[-_ ]?mail|newsletter)$'",
    " OR lower(COALESCE(utm_source,'')) ~ '^(e[-_ ]?mail|newsletter|mailchimp|substack|convertkit|kit|klaviyo|sendgrid|beehiiv|brevo|mailerlite|buttondown)$'",
    " OR lower(COALESCE(referrer_host,'')) ~ ",
    email_hosts!(),
    " THEN 'Email'",
    " WHEN lower(COALESCE(utm_source,'')) ~ ",
    search_sources!(),
    " OR lower(COALESCE(utm_source,'')) ~ ",
    search_hosts!(),
    " OR lower(COALESCE(referrer_host,'')) ~ ",
    search_hosts!(),
    " THEN 'Organic Search'",
    " WHEN lower(COALESCE(utm_source,'')) ~ ",
    social_sources!(),
    " OR lower(COALESCE(utm_source,'')) ~ ",
    social_hosts!(),
    " OR lower(COALESCE(referrer_host,'')) ~ ",
    social_hosts!(),
    " THEN 'Organic Social'",
    " WHEN utm_source IS NULL AND utm_medium IS NULL AND utm_campaign IS NULL AND utm_content IS NULL AND utm_term IS NULL AND referrer_host IS NULL THEN 'Direct'",
    " WHEN referrer_host IS NULL OR ",
    internal_referrer!($hosts),
    " THEN 'Other Campaign'",
    " ELSE 'Referral' END"
        )
    };
}

pub const CHANNEL_SQL: &str = channel_sql!("$5");

/// Organic Search landing pages and their attributable conversions. Binds: $1 site, $2/$3 the
/// UTC range, $4 internal hosts. Each human session's first page view in the range decides its
/// landing path and channel; a session converts when one of its goal completions follows that
/// landing within the range. Returns `(path, sessions, converting_sessions)`.
pub const ORGANIC_LANDINGS_SQL: &str = concat!(
    "WITH landing AS (
       SELECT DISTINCT ON (session_id) session_id, path, occurred_at, ",
    channel_sql!("$4"),
    " AS channel
       FROM events
       WHERE site_id=$1 AND occurred_at >= $2 AND occurred_at < $3
         AND traffic_class='human' AND event_name='pageview'
       ORDER BY session_id, occurred_at, id),
     conversions AS (
       SELECT e.session_id, max(gc.occurred_at) AS last_goal
       FROM goal_completions gc JOIN events e ON e.id=gc.event_id
       WHERE gc.site_id=$1 AND e.site_id=$1 AND e.traffic_class='human'
         AND gc.occurred_at >= $2 AND gc.occurred_at < $3
       GROUP BY e.session_id)
     SELECT coalesce(nullif(rtrim(l.path, '/'), ''), '/'), count(*)::float8,
       count(*) FILTER (WHERE c.last_goal >= l.occurred_at)::float8
     FROM landing l LEFT JOIN conversions c USING (session_id)
     WHERE l.channel='Organic Search' GROUP BY 1"
);

/// Goal completions per local day. Binds: $1 site, $2/$3 the UTC range, $4 the SQL timezone.
pub const DAILY_CONVERSIONS_SQL: &str =
    "SELECT (gc.occurred_at AT TIME ZONE $4)::date, count(*)::float8
     FROM goal_completions gc JOIN events e ON e.id=gc.event_id
     WHERE gc.site_id=$1 AND e.site_id=$1 AND e.traffic_class='human'
       AND gc.occurred_at >= $2 AND gc.occurred_at < $3 GROUP BY 1";

/// Search Console totals per query and page. Binds: $1 site, $2/$3 inclusive dates.
pub const SEARCH_QUERY_PAGES_SQL: &str =
    "SELECT query, split_part(split_part(page,'?',1),'#',1), sum(clicks)::float8, sum(impressions)::float8,
            (sum(position*impressions)/NULLIF(sum(impressions),0))::float8
     FROM search_console_metrics
     WHERE site_id=$1 AND metric_date BETWEEN $2 AND $3 AND query<>'' AND page<>''
     GROUP BY 1, 2";

/// Search Console clicks per page and day. Binds: $1 site, $2/$3 inclusive dates.
pub const SEARCH_PAGE_DAILY_CLICKS_SQL: &str =
    "SELECT split_part(split_part(page,'?',1),'#',1), metric_date, sum(clicks)::float8 FROM search_console_metrics
     WHERE site_id=$1 AND metric_date BETWEEN $2 AND $3 AND page<>''
     GROUP BY 1, 2";

/// [`CHANNEL_SQL`] with the internal hosts bound at another placeholder, for queries whose
/// other parameters already use $5.
pub const CHANNEL_SQL_AT_4: &str = channel_sql!("$4");
pub const CHANNEL_SQL_AT_6: &str = channel_sql!("$6");

/// A source by platform name, so www.google.com and utm_source=google are both Google;
/// unrecognised sources fall back to the source dimension.
pub const SOURCE_NAME_SQL: &str = concat!(
    "CASE",
    " WHEN utm_source IS NULL AND referrer_host IS NOT NULL AND ",
    internal_referrer!(),
    " THEN '(internal)'",
    r" WHEN lower(COALESCE(utm_source,referrer_host,'')) ~ '^(chatgpt(\.com)?|openai|chat\.openai\.com|(www\.)?chatgpt\.com)$' THEN 'ChatGPT'",
    r" WHEN lower(COALESCE(utm_source,referrer_host,'')) ~ '^(perplexity|(www\.)?perplexity\.ai)$' THEN 'Perplexity'",
    r" WHEN lower(COALESCE(utm_source,referrer_host,'')) ~ '^(claude|claude\.ai)$' THEN 'Claude'",
    r" WHEN lower(COALESCE(utm_source,referrer_host,'')) ~ '^(gemini|gemini\.google\.com|bard\.google\.com)$' THEN 'Gemini'",
    r" WHEN lower(COALESCE(utm_source,referrer_host,'')) ~ '^(copilot|copilot\.microsoft\.com)$' THEN 'Copilot'",
    r" WHEN lower(COALESCE(utm_source,referrer_host,'')) ~ '^(google|google\.com|(www\.)?google\.(com|[a-z]{2}|co\.[a-z]{2}|com\.[a-z]{2}))$' THEN 'Google'",
    r" WHEN lower(COALESCE(utm_source,referrer_host,'')) ~ '^(bing|(www\.)?bing\.com)$' THEN 'Bing'",
    r" WHEN lower(COALESCE(utm_source,referrer_host,'')) ~ '^(duckduckgo|ddg|(www\.|html\.|lite\.)?duckduckgo\.com)$' THEN 'DuckDuckGo'",
    r" WHEN lower(COALESCE(utm_source,referrer_host,'')) ~ '^(yahoo|(search\.|www\.)?yahoo\.com)$' THEN 'Yahoo'",
    r" WHEN lower(COALESCE(utm_source,referrer_host,'')) ~ '^(ecosia|(www\.)?ecosia\.org)$' THEN 'Ecosia'",
    r" WHEN lower(COALESCE(utm_source,referrer_host,'')) ~ '^(brave|search\.brave\.com)$' THEN 'Brave Search'",
    r" WHEN lower(COALESCE(utm_source,referrer_host,'')) ~ '^(facebook|fb|fb\.com|([a-z]+\.)?facebook\.com)$' THEN 'Facebook'",
    r" WHEN lower(COALESCE(utm_source,referrer_host,'')) ~ '^(instagram|ig|([a-z]+\.)?instagram\.com)$' THEN 'Instagram'",
    r" WHEN lower(COALESCE(utm_source,referrer_host,'')) ~ '^(twitter|x|t\.co|(www\.)?(twitter|x)\.com)$' THEN 'X'",
    r" WHEN lower(COALESCE(utm_source,referrer_host,'')) ~ '^(linkedin|lnkd\.in|([a-z]+\.)?linkedin\.com)$' THEN 'LinkedIn'",
    r" WHEN lower(COALESCE(utm_source,referrer_host,'')) ~ '^(reddit|([a-z]+\.)?reddit\.com)$' THEN 'Reddit'",
    r" WHEN lower(COALESCE(utm_source,referrer_host,'')) ~ '^(youtube|youtu\.be|([a-z]+\.)?youtube\.com)$' THEN 'YouTube'",
    " ELSE ",
    "COALESCE(utm_source,CASE WHEN referrer_host IS NULL THEN '(direct)' WHEN ",
    internal_referrer!(),
    " THEN '(internal)' ELSE referrer_host END)",
    " END"
);

/// Event dimensions, in the order tool schemas list them.
pub const EVENT_DIMENSIONS: &[Dimension] = &[
    Dimension {
        name: "page",
        sql: "path",
        time: false,
    },
    // The page's host, for a site served on several hosts (www, app, docs subdomains).
    Dimension {
        name: "hostname",
        sql: r"COALESCE(lower(substring(url from '^[a-zA-Z][a-zA-Z0-9+.-]*://(?:[^/?#@]*@)?(\[[^]/?#]+\]|[^/:?#]+)')),'unknown')",
        time: false,
    },
    Dimension {
        name: "referrer",
        sql: REFERRER_SQL,
        time: false,
    },
    Dimension {
        name: "country",
        sql: "COALESCE(country_code::text,'unknown')",
        time: false,
    },
    Dimension {
        name: "region",
        sql: "COALESCE(region,'unknown')",
        time: false,
    },
    Dimension {
        name: "city",
        sql: "COALESCE(city,'unknown')",
        time: false,
    },
    Dimension {
        name: "device",
        sql: "COALESCE(device_type,'unknown')",
        time: false,
    },
    Dimension {
        name: "browser",
        sql: "COALESCE(browser,'unknown')",
        time: false,
    },
    Dimension {
        name: "os",
        sql: "COALESCE(os,'unknown')",
        time: false,
    },
    Dimension {
        name: "campaign",
        sql: "COALESCE(utm_campaign,'(none)')",
        time: false,
    },
    Dimension {
        name: "source",
        sql: SOURCE_SQL,
        time: false,
    },
    Dimension {
        name: "channel",
        sql: CHANNEL_SQL,
        time: false,
    },
    Dimension {
        name: "source_name",
        sql: SOURCE_NAME_SQL,
        time: false,
    },
    Dimension {
        name: "medium",
        sql: "COALESCE(utm_medium,'(none)')",
        time: false,
    },
    Dimension {
        name: "event_name",
        sql: "event_name",
        time: false,
    },
    // The value of the custom event property named by $6 (the propertyKey argument).
    Dimension {
        name: "event_property",
        sql: "COALESCE(properties->>$6,'(not set)')",
        time: false,
    },
    // Who sent the event: human, likely automated (a heuristic such as a hosting network,
    // webdriver or rapid browsing), declared bot (a crawler that names itself), or internal.
    // Written with ::text so a traffic view's rewrite of traffic_class='human' never touches it.
    Dimension {
        name: "traffic_class",
        sql: "CASE WHEN traffic_class::text='human' THEN 'human'
          WHEN bot_reason IS NOT NULL THEN 'likely automated'
          WHEN traffic_class::text='internal' THEN 'internal' ELSE 'declared bot' END",
        time: false,
    },
    // Why automated traffic was classified so: the heuristic and the network or crawler name.
    Dimension {
        name: "automation",
        sql: "CASE WHEN bot_reason IS NOT NULL
            THEN bot_reason||COALESCE(': '||automation_name,'')
          ELSE COALESCE(automation_name,'(none)') END",
        time: false,
    },
    Dimension {
        name: "content",
        sql: "COALESCE(content_id,'(not set)')",
        time: false,
    },
    // The first and last page of the event's session within the range: see `is_session`.
    Dimension {
        name: "entry_page",
        sql: "COALESCE(entry_page,'(none)')",
        time: false,
    },
    Dimension {
        name: "exit_page",
        sql: "COALESCE(exit_page,'(none)')",
        time: false,
    },
    // The source of the session's first page view: where the visit came from.
    Dimension {
        name: "entry_source",
        sql: "COALESCE(entry_source,'(none)')",
        time: false,
    },
    Dimension {
        name: "entry_channel",
        sql: "COALESCE(entry_channel,'(none)')",
        time: false,
    },
    // Time buckets in the site's timezone, bound as $4 by every event report.
    Dimension {
        name: "date",
        sql: "to_char(occurred_at AT TIME ZONE $4,'YYYY-MM-DD')",
        time: true,
    },
    Dimension {
        name: "week",
        sql: "to_char(date_trunc('week',occurred_at AT TIME ZONE $4),'YYYY-MM-DD')",
        time: true,
    },
    Dimension {
        name: "month",
        sql: "to_char(occurred_at AT TIME ZONE $4,'YYYY-MM')",
        time: true,
    },
    Dimension {
        name: "hour",
        // With the UTC offset, so the hour that repeats when clocks fall back is two buckets.
        sql: "to_char(occurred_at AT TIME ZONE $4,'YYYY-MM-DD HH24:00')
          || CASE WHEN (occurred_at AT TIME ZONE $4) < (occurred_at AT TIME ZONE 'UTC')
               THEN '-' ELSE '+' END
          || to_char(abs(extract(epoch FROM (occurred_at AT TIME ZONE $4)
               - (occurred_at AT TIME ZONE 'UTC')))::int / 3600,'FM00')
          || ':'
          || to_char(abs(extract(epoch FROM (occurred_at AT TIME ZONE $4)
               - (occurred_at AT TIME ZONE 'UTC')))::int % 3600 / 60,'FM00')",
        time: true,
    },
];

/// Search Console dimensions over `search_console_metrics`.
pub const SEARCH_CONSOLE_DIMENSIONS: &[Dimension] = &[
    Dimension {
        name: "query",
        sql: "query",
        time: false,
    },
    Dimension {
        name: "page",
        sql: "page",
        time: false,
    },
    Dimension {
        name: "country",
        sql: "country",
        time: false,
    },
    Dimension {
        name: "device",
        sql: "device",
        time: false,
    },
    Dimension {
        name: "date",
        sql: "metric_date::text",
        time: true,
    },
];

/// The zone name to give PostgreSQL's `AT TIME ZONE` for a site timezone. A few IANA zones
/// share their name with an abbreviation PostgreSQL resolves first as a fixed offset (CET is
/// always UTC+1 there, though the zone observes summer time), so those use a region zone
/// with the same rules.
pub fn sql_timezone(name: &str) -> &str {
    match name {
        "CET" | "MET" => "Europe/Brussels",
        "EET" => "Europe/Athens",
        "WET" => "Europe/Lisbon",
        other => other,
    }
}

/// Whether a dimension describes the event's session (its entry or exit page), which a
/// report computes by joining each session's page views in the range.
pub fn is_session(dimension: &Dimension) -> bool {
    matches!(
        dimension.name,
        "entry_page" | "exit_page" | "entry_source" | "entry_channel"
    )
}

pub fn find(dimensions: &'static [Dimension], name: &str) -> Option<&'static Dimension> {
    dimensions.iter().find(|dimension| dimension.name == name)
}

/// Dimension names, for tool schemas.
pub fn names(dimensions: &[Dimension]) -> Vec<&'static str> {
    dimensions.iter().map(|dimension| dimension.name).collect()
}

/// How a filter compares a dimension's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Eq,
    Neq,
    Contains,
    NotContains,
    StartsWith,
    NotStartsWith,
    In,
    NotIn,
}

pub const OPS: &[&str] = &[
    "eq",
    "neq",
    "contains",
    "not_contains",
    "starts_with",
    "not_starts_with",
    "in",
    "not_in",
];

impl Op {
    fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "eq" => Self::Eq,
            "neq" => Self::Neq,
            "contains" => Self::Contains,
            "not_contains" => Self::NotContains,
            "starts_with" => Self::StartsWith,
            "not_starts_with" => Self::NotStartsWith,
            "in" => Self::In,
            "not_in" => Self::NotIn,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Eq => "eq",
            Self::Neq => "neq",
            Self::Contains => "contains",
            Self::NotContains => "not_contains",
            Self::StartsWith => "starts_with",
            Self::NotStartsWith => "not_starts_with",
            Self::In => "in",
            Self::NotIn => "not_in",
        }
    }

    fn takes_list(self) -> bool {
        matches!(self, Self::In | Self::NotIn)
    }
}

/// A value bound to a filter's placeholder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Bind {
    Text(String),
    List(Vec<String>),
}

/// One validated filter: rows whose dimension value matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filter {
    pub dimension: &'static Dimension,
    pub op: Op,
    pub value: Bind,
}

pub const MAX_FILTERS: usize = 10;
pub const MAX_VALUES: usize = 50;
// Kept small enough that the largest valid filter list fits the 2 MiB request body limit
// even when every character is a 12-byte JSON escape (10 x 50 x 256 x 12 ≈ 1.5 MiB).
pub const MAX_VALUE_LENGTH: usize = 256;

/// Reads `[{dimension, op, value}]`. `in` and `not_in` take a list of strings; the other
/// operators take one string. Comparisons are exact, except `contains` and `not_contains`,
/// which ignore case.
pub fn parse_filters(
    dimensions: &'static [Dimension],
    input: Option<&Value>,
) -> Result<Vec<Filter>, String> {
    let Some(input) = input else {
        return Ok(Vec::new());
    };
    let items = input.as_array().ok_or("filters must be an array")?;
    if items.len() > MAX_FILTERS {
        return Err(format!("at most {MAX_FILTERS} filters are allowed"));
    }
    items
        .iter()
        .map(|item| {
            let fields = item.as_object().ok_or("each filter must be an object")?;
            if let Some(key) = fields
                .keys()
                .find(|key| !matches!(key.as_str(), "dimension" | "op" | "value"))
            {
                return Err(format!(
                    "unknown filter property {key}; use dimension, op and value"
                ));
            }
            let name = item["dimension"]
                .as_str()
                .ok_or("each filter needs a dimension")?;
            let dimension =
                find(dimensions, name).ok_or_else(|| format!("invalid filter dimension {name}"))?;
            let op = item["op"]
                .as_str()
                .and_then(Op::parse)
                .ok_or_else(|| format!("invalid filter op; use one of {}", OPS.join(", ")))?;
            let text = |value: &Value| -> Result<String, String> {
                let value = value
                    .as_str()
                    .ok_or("filter values must be strings")?
                    .to_owned();
                if value.chars().count() > MAX_VALUE_LENGTH {
                    return Err("filter value is too long".into());
                }
                if value.contains('\0') {
                    return Err("filter values cannot contain NUL characters".into());
                }
                Ok(value)
            };
            let value = if op.takes_list() {
                let values = item["value"]
                    .as_array()
                    .ok_or("in and not_in filters take a list of values")?;
                if values.is_empty() || values.len() > MAX_VALUES {
                    return Err(format!(
                        "in and not_in filters take 1 to {MAX_VALUES} values"
                    ));
                }
                Bind::List(values.iter().map(text).collect::<Result<_, _>>()?)
            } else {
                Bind::Text(text(&item["value"])?)
            };
            Ok(Filter {
                dimension,
                op,
                value,
            })
        })
        .collect()
}

/// `AND`-joined conditions for `filters`, each preceded by ` AND `, numbering placeholders
/// from `*next`, and the values to bind to them in order.
pub fn conditions(filters: &[Filter], next: &mut usize) -> (String, Vec<Bind>) {
    let mut sql = String::new();
    let mut binds = Vec::new();
    for filter in filters {
        let column = filter.dimension.sql;
        let n = *next;
        *next += 1;
        let condition = match filter.op {
            Op::Eq => format!("({column}) = ${n}"),
            Op::Neq => format!("({column}) IS DISTINCT FROM ${n}"),
            Op::Contains => format!("strpos(lower({column}), lower(${n})) > 0"),
            Op::NotContains => format!("COALESCE(strpos(lower({column}), lower(${n})), 0) = 0"),
            Op::StartsWith => format!("starts_with({column}, ${n})"),
            Op::NotStartsWith => format!("NOT COALESCE(starts_with({column}, ${n}), false)"),
            Op::In => format!("({column}) = ANY(${n}::text[])"),
            Op::NotIn => format!("NOT COALESCE(({column}) = ANY(${n}::text[]), false)"),
        };
        sql.push_str(" AND ");
        sql.push_str(&condition);
        binds.push(filter.value.clone());
    }
    (sql, binds)
}

/// Filters as given, echoed in a report so its numbers can be reproduced.
pub fn describe(filters: &[Filter]) -> Value {
    Value::Array(
        filters
            .iter()
            .map(|filter| {
                let op = filter.op.as_str();
                let value = match &filter.value {
                    Bind::Text(value) => Value::from(value.clone()),
                    Bind::List(values) => Value::from(values.clone()),
                };
                serde_json::json!({"dimension":filter.dimension.name,"op":op,"value":value})
            })
            .collect(),
    )
}

/// Binds `binds` onto a query in order.
pub fn bind_all<'q, O>(
    mut query: sqlx::query::QueryAs<'q, sqlx::Postgres, O, sqlx::postgres::PgArguments>,
    binds: &'q [Bind],
) -> sqlx::query::QueryAs<'q, sqlx::Postgres, O, sqlx::postgres::PgArguments> {
    for bind in binds {
        query = match bind {
            Bind::Text(value) => query.bind(value),
            Bind::List(values) => query.bind(values),
        };
    }
    query
}

/// [`bind_all`] for a scalar query.
pub fn bind_all_scalar<'q, O>(
    mut query: sqlx::query::QueryScalar<'q, sqlx::Postgres, O, sqlx::postgres::PgArguments>,
    binds: &'q [Bind],
) -> sqlx::query::QueryScalar<'q, sqlx::Postgres, O, sqlx::postgres::PgArguments> {
    for bind in binds {
        query = match bind {
            Bind::Text(value) => query.bind(value),
            Bind::List(values) => query.bind(values),
        };
    }
    query
}
