//! Files with one word per line and something about it: splitting them into cells, and finding the column that says how common a
//! word is (SPEC §3.4).

/// A cell in quotes longer than this is one with a stray quote.
const MAX_QUOTED: usize = 10_000;

/// Records of a CSV file or the like, without empty ones and comments (`#`). A cell in quotes may hold the delimiter, line breaks and
/// doubled quotes; a quote that isn't closed at the end of a cell is an ordinary character.
pub fn records(text: &str, delimiter: char) -> Vec<Vec<String>> {
    let (mut out, mut row, mut cell) = (vec![], vec![], String::new());
    let mut rest = text;
    let mut start = true; // of a record
    while let Some(c) = rest.chars().next() {
        if start && c == '#' {
            rest = &rest[rest.find(['\n', '\r']).unwrap_or(rest.len())..];
            continue;
        }
        start = false;
        if c == '"'
            && cell.trim().is_empty()
            && let Some((inside, after)) = quoted(&rest[1..], delimiter)
        {
            cell = inside;
            rest = after;
            continue;
        }
        rest = &rest[c.len_utf8()..];
        match c {
            '\n' | '\r' => {
                row.push(std::mem::take(&mut cell));
                out.push(std::mem::take(&mut row));
                start = true;
            }
            c if c == delimiter => row.push(std::mem::take(&mut cell)),
            c => cell.push(c),
        }
    }
    row.push(cell);
    out.push(row);
    out.retain(|r| r.iter().any(|c| !c.trim().is_empty()));
    out
}

/// What is in quotes, given the text after the first one, and what follows.
fn quoted(text: &str, delimiter: char) -> Option<(String, &str)> {
    let mut inside = String::new();
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if i > MAX_QUOTED {
            return None;
        }
        if c != '"' {
            inside.push(c);
        } else if chars.next_if(|(_, c)| *c == '"').is_some() {
            inside.push('"');
        } else {
            let after = text[i + 1..].trim_start_matches(|c| c == ' ' && c != delimiter);
            return (after.is_empty() || after.starts_with([delimiter, '\n', '\r'])).then_some((inside, after));
        }
    }
    None
}

/// A number without what may stand around it: a rank's dot (`1.`, `1)`), a percent sign.
fn bare(cell: &str) -> &str {
    let c = cell.trim().trim_end_matches('%').trim_end();
    c.strip_suffix(['.', ')', ':']).filter(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit())).unwrap_or(c)
}

/// Whether `sep` splits `s` as it splits thousands: 1 to 3 digits, then always 3.
fn thousands(s: &str, sep: char) -> bool {
    let mut groups = s.split(sep);
    let first = groups.next().unwrap_or("");
    (1..=3).contains(&first.len()) && !first.starts_with('0') && groups.all(|g| g.len() == 3)
}

/// The value of a number, reading `decimal` as the decimal mark; the other of "." and "," splits thousands.
fn value(cell: &str, decimal: char) -> Option<f64> {
    let s = bare(cell);
    if !s.starts_with(|c: char| c.is_ascii_digit()) && !(s.starts_with(['.', ',']) && s.len() > 1) {
        return None;
    }
    if let Ok(n) = s.replace(decimal, ".").parse::<f64>()
        && (decimal == '.' || !s.contains('.'))
    {
        return Some(n); // also 1.2e-5
    }
    let (whole, part) = s.split_once(decimal).unwrap_or((s, "0"));
    let sep = ['.', ',', '_', '\''].into_iter().find(|c| *c != decimal && whole.contains(*c))?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (thousands(whole, sep) && digits(&whole.replace(sep, "")) && digits(part)).then(|| format!("{}.{part}", whole.replace(sep, "")).parse().ok())?
}

pub fn is_number(cell: &str) -> bool {
    value(cell, '.').or_else(|| value(cell, ',')).is_some()
}

/// The numbers of a column. "1.234" can be a thousand or a decimal: the others of the column say which.
fn numbers(cells: &[Option<&str>]) -> Vec<Option<f64>> {
    let as_decimal = |mark: char| {
        cells.iter().flatten().filter(|c| {
            let s = bare(c);
            s.contains(mark) && value(s, mark).is_some() && !(thousands(s, mark) && s.bytes().all(|b| b.is_ascii_digit() || b == mark as u8))
        }).count()
    };
    let decimal = match (as_decimal('.'), as_decimal(',')) {
        (0, 0) => None,
        (dots, commas) => Some(if dots >= commas { '.' } else { ',' }),
    };
    cells
        .iter()
        .map(|c| {
            let c = (*c)?;
            match decimal {
                Some(d) => value(c, d),
                // Only whole numbers: every "." and "," splits thousands.
                None => value(c, ',').filter(|_| !bare(c).contains(',')).or_else(|| value(c, '.')),
            }
        })
        .collect()
}

/// How a list says how common its words are.
#[derive(Debug, PartialEq)]
pub enum Order {
    /// By the order of the lines.
    Lines,
    /// By a value for each row, such as a count: the highest is the most common.
    Highest(Vec<Option<f64>>),
    /// By a rank for each row.
    Lowest(Vec<Option<f64>>),
}

const COUNTS: &[&str] = &["count", "counts", "freq", "freq.", "frequency", "frequencies", "occurrences", "raw count", "fpm", "ppm", "ipm", "per million", "frecuencia", "ocurrencias", "häufigkeit", "fréquence"];
const RANKS: &[&str] = &["rank", "ranking", "rang", "rango"];

struct Column {
    values: Vec<Option<f64>>,
    /// Of neighbouring rows, how many go up, stay and go down.
    up: usize,
    same: usize,
    down: usize,
    /// Goes up by exactly one.
    by_one: usize,
    percent: bool,
    heading: Option<Heading>,
}

#[derive(PartialEq, Clone, Copy)]
enum Heading {
    Count,
    Rank,
    Other,
}

impl Column {
    fn new(cells: &[Option<&str>], heading: Option<&str>) -> Self {
        let values = numbers(cells);
        let all: Vec<f64> = values.iter().flatten().copied().collect();
        let steps = |f: &dyn Fn(f64) -> bool| all.windows(2).filter(|w| f(w[1] - w[0])).count();
        let heading = heading.map(|h| h.trim().to_lowercase()).filter(|h| !h.is_empty()).map(|h| {
            if COUNTS.contains(&h.as_str()) {
                Heading::Count
            } else if RANKS.contains(&h.as_str()) {
                Heading::Rank
            } else {
                Heading::Other
            }
        });
        Column {
            up: steps(&|d| d > 0.0),
            same: steps(&|d| d == 0.0),
            down: steps(&|d| d < 0.0),
            by_one: steps(&|d| d == 1.0),
            percent: cells.iter().flatten().filter(|c| c.trim_end().ends_with('%')).count() * 2 > cells.len(),
            values,
            heading,
        }
    }

    fn steps(&self) -> usize {
        (self.up + self.same + self.down).max(1)
    }
    /// Numbers the lines: 1, 2, 3, with gaps where the list was cut.
    fn numbers_lines(&self) -> bool {
        self.by_one * 10 >= self.steps() * 9
    }
    fn falls(&self) -> bool {
        self.down > 0 && self.up * 100 <= self.steps()
    }
    fn rises(&self) -> bool {
        self.up > 0 && self.down * 100 <= self.steps()
    }
    /// All different whole numbers from 1 to about how many there are, in any order: no counts look like that.
    fn is_ranks(&self) -> bool {
        let mut v: Vec<f64> = self.values.iter().flatten().copied().collect();
        v.sort_by(f64::total_cmp);
        v.dedup();
        let n = self.values.iter().flatten().count();
        v.len() * 100 >= n * 99 && v.iter().all(|x| x.fract() == 0.0) && v.first().is_some_and(|x| (0.0..=10.0).contains(x)) && v.last().is_some_and(|x| *x <= n as f64 * 1.5 + 10.0)
    }
    /// A few words are very common and most are rare.
    fn is_steep(&self) -> bool {
        let mut v: Vec<f64> = self.values.iter().flatten().copied().collect();
        v.sort_by(f64::total_cmp);
        v.last().is_some_and(|max| *max >= 10.0 * v[v.len() / 2])
    }
    /// Whether the rows in the order of this column (highest first; for `ranks`, lowest first) are also in that of the other.
    fn agrees(&self, other: &Column, ranks: bool) -> bool {
        let sign = if ranks { -1.0 } else { 1.0 };
        let mut rows: Vec<(f64, f64)> = self.values.iter().zip(&other.values).filter_map(|(a, b)| Some(((*a)? * sign, (*b)?))).collect();
        rows.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.total_cmp(&a.1)));
        rows.windows(2).filter(|w| w[1].1 > w[0].1).count() * 50 <= rows.len()
    }
}

/// Find out from the columns beside the words how the rows are to be ordered. `columns` has the cells and the heading of each; `None` if
/// the columns contradict each other or could mean either.
pub fn order(columns: &[(Vec<Option<&str>>, Option<&str>)]) -> Option<Order> {
    let mostly_numbers = |cells: &[Option<&str>]| cells.iter().flatten().filter(|c| is_number(c)).count() * 2 > cells.len();
    let all: Vec<Column> = columns.iter().filter(|c| mostly_numbers(&c.0)).map(|c| Column::new(&c.0, c.1)).collect();
    if all.is_empty() {
        return Some(Order::Lines);
    }
    let highest = |c: &Column| Some(Order::Highest(c.values.clone()));
    let lowest = |c: &Column| Some(Order::Lowest(c.values.clone()));
    // A heading says it, unless the numbers can't be that.
    if let Some(c) = all.iter().find(|c| c.heading == Some(Heading::Count) && !c.numbers_lines()) {
        return highest(c);
    }
    let rank = all
        .iter()
        .find(|c| c.heading == Some(Heading::Rank) && !c.falls())
        .or_else(|| all.iter().find(|c| c.numbers_lines()))
        .or_else(|| all.iter().find(|c| c.is_ranks() && !c.falls()));
    // A sum that grows from line to line (12%, 20%, 25%) is no count, nor is a column where all is the same. Counts can go up too, from the
    // rarest word on, but then many words have the same.
    let sum = |c: &Column| c.rises() && (rank.is_some() || c.same * 10 < c.steps());
    let mut counts: Vec<&Column> =
        all.iter().filter(|c| !rank.is_some_and(|r| std::ptr::eq(r, *c)) && !c.numbers_lines() && c.same < c.steps() && !sum(c)).collect();
    counts.sort_by_key(|c| c.percent);
    if let Some(c) = counts.iter().find(|c| c.falls()) {
        return highest(c); // the file is in this order already
    }
    match (counts.as_slice(), rank) {
        ([], Some(r)) => lowest(r),
        ([], None) if all.iter().all(|c| c.up + c.down == 0) => Some(Order::Lines),
        (_, Some(r)) if r.heading == Some(Heading::Rank) => lowest(r),
        // Beside a rank there can be anything, such as the length of the word. Unless the lines are only numbered, both say the same.
        ([c, others @ ..], _) if others.iter().all(|o| c.agrees(o, false)) && rank.is_none_or(|r| if r.numbers_lines() { c.is_steep() } else { r.agrees(c, true) }) => highest(c),
        _ => None,
    }
}
