//! Body composition estimates from weight, resistance and a profile.
//!
//! Published regression equations, not Rowenta's (which are not public):
//! - Fat-free mass and body water: Sun et al., Am J Clin Nutr 2003;77:331-340
//! - Skeletal muscle: Janssen et al., J Appl Physiol 2000;89:465-471
//! - Resting energy: Katch-McArdle, from fat-free mass
//! - Muscle mass and bone: fat-free mass split 95 to 5, the way the vendor's app does it.
//!   So "muscle mass" is everything except fat and bone, water and organs included, and not
//!   only skeletal muscle.
//!
//! They were fitted to hand-to-foot resistance in adults. This scale measures foot to foot,
//! so the trend is more meaningful than the absolute value.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Person {
    pub male: bool,
    pub birth_year: i32,
    pub height_cm: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Composition {
    pub fat_pct: f64,
    pub water_pct: f64,
    /// Everything except fat and bone.
    pub muscle_pct: f64,
    pub bone_pct: f64,
    /// Only the muscles that move you, so far less than `muscle_pct`.
    pub skeletal_pct: f64,
    pub bmr_kcal: f64,
}

const BONE_SHARE: f64 = 0.05;

pub fn bmi(kg: f64, p: &Person) -> f64 {
    kg / (p.height_cm / 100.0).powi(2)
}

/// None without a resistance, or when the inputs give something no adult body has.
pub fn composition(kg: f64, ohm: Option<u16>, year: i32, p: &Person) -> Option<Composition> {
    let r = ohm? as f64;
    let age = (year - p.birth_year) as f64;
    let index = p.height_cm.powi(2) / r;
    let (lean, water) = if p.male {
        (-10.68 + 0.65 * index + 0.26 * kg + 0.02 * r, 1.20 + 0.45 * index + 0.18 * kg)
    } else {
        (-9.53 + 0.69 * index + 0.17 * kg + 0.02 * r, 3.75 + 0.45 * index + 0.11 * kg)
    };
    let skeletal = 0.401 * index + if p.male { 3.825 } else { 0.0 } - 0.071 * age + 5.102;
    let c = Composition {
        fat_pct: 100.0 * (1.0 - lean / kg),
        water_pct: 100.0 * water / kg,
        muscle_pct: 100.0 * lean * (1.0 - BONE_SHARE) / kg,
        bone_pct: 100.0 * lean * BONE_SHARE / kg,
        skeletal_pct: 100.0 * skeletal / kg,
        bmr_kcal: 370.0 + 21.6 * lean,
    };
    let sane = (3.0..65.0).contains(&c.fat_pct)
        && (25.0..80.0).contains(&c.water_pct)
        && (10.0..65.0).contains(&c.skeletal_pct);
    sane.then_some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worked_example() {
        let p = Person { male: true, birth_year: 1990, height_cm: 178.0 };
        let c = composition(72.40, Some(540), 2026, &p).unwrap();
        // By hand: index 58.67, lean 57.08 kg, water 40.64 kg, skeletal muscle 29.90 kg
        assert!((c.fat_pct - 21.2).abs() < 0.1, "{c:?}");
        assert!((c.water_pct - 56.1).abs() < 0.1, "{c:?}");
        assert!((c.skeletal_pct - 41.3).abs() < 0.1, "{c:?}");
        assert!((c.fat_pct + c.muscle_pct + c.bone_pct - 100.0).abs() < 1e-9, "{c:?}");
        assert!((bmi(72.40, &p) - 22.85).abs() < 0.05);
    }

    #[test]
    fn refuses_to_invent_numbers() {
        let p = Person { male: true, birth_year: 1990, height_cm: 178.0 };
        assert_eq!(composition(72.40, None, 2026, &p), None);
        assert_eq!(composition(30.0, Some(300), 2026, &p), None);
    }
}
