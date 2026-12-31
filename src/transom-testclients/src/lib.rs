//! Shared helpers for the test clients.

/// Parses "#rrggbb" (or "rrggbb") into (r, g, b).
pub fn parse_colour(s: &str) -> Result<(u8, u8, u8), String> {
    let h = s.trim_start_matches('#');
    if h.len() != 6 {
        return Err(format!("'{s}' is not a colour like #e04020"));
    }
    let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).map_err(|_| format!("'{s}' is not a colour like #e04020"));
    Ok((byte(0)?, byte(2)?, byte(4)?))
}

/// Arguments: COLOUR [WIDTH HEIGHT]; defaults 400 x 300.
pub fn args() -> Result<((u8, u8, u8), u32, u32), String> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let colour = parse_colour(a.first().ok_or("usage: COLOUR [WIDTH HEIGHT]")?)?;
    let w = a.get(1).map_or(Ok(400), |v| v.parse().map_err(|_| "bad width".to_string()))?;
    let h = a.get(2).map_or(Ok(300), |v| v.parse().map_err(|_| "bad height".to_string()))?;
    Ok((colour, w, h))
}
