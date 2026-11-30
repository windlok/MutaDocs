//! İsteğe bağlı içerik (optional content) görünürlük modeli
//! (ISO 32000-1, 8.11).
//!
//! PDF'te içerik katmanları iki türle tanımlanır:
//!
//! - **OCG** (optional content group) — bir katman grubu; katalogdaki
//!   `/OCProperties /OCGs` listesinde yer alır ve `/D` sözlüğündeki
//!   `/ON`/`/OFF` listeleriyle görünürlük durumu belirlenir.
//! - **OCMD** (optional content membership dictionary) — OCG'leri birleştiren
//!   ve `/P` politikasıyla görünürlüğünü belirleyen bir sözlüktür.
//!
//! Bu modül, katalog verisinden hesaplanan görünürlük durumunu taşır ve
//! bir OCG/OCMD'nin görünür olup olmadığını belirler.

use std::collections::{HashMap, HashSet};

/// OCMD görünürlük politikası (`/P`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OcPolicy {
    /// Listelenen gruplardan **herhangi biri** görünürse içerik görünür
    /// (varsayılan).
    #[default]
    AnyOn,
    /// Listelenen gruplardan **herhangi biri** görünmezse içerik görünür.
    AnyOff,
    /// Listelenen grupların **hepsi** görünürse içerik görünür.
    AllOn,
    /// Listelenen grupların **hepsi** görünmezse içerik görünür.
    AllOff,
}

impl OcPolicy {
    /// Adından politikayı çözer.
    pub fn from_name(name: &str) -> Self {
        match name {
            "AnyOff" => OcPolicy::AnyOff,
            "AllOn" => OcPolicy::AllOn,
            "AllOff" => OcPolicy::AllOff,
            _ => OcPolicy::AnyOn,
        }
    }

    /// Adından politikayı çözer (geçersiz adlar `None` döner).
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "AnyOn" => Some(OcPolicy::AnyOn),
            "AnyOff" => Some(OcPolicy::AnyOff),
            "AllOn" => Some(OcPolicy::AllOn),
            "AllOff" => Some(OcPolicy::AllOff),
            _ => None,
        }
    }
}

/// İsteğe bağlı içerik görünürlük durumu.
#[derive(Debug, Clone, Default)]
pub struct OptionalContent {
    /// Görünür OCG nesne numaraları.
    pub visible: HashSet<u32>,
    /// OCMD nesne numarası → (politika, üye OCG/OCMD nesne numaraları,
    /// `/VE` görünürlük ifadesi).
    pub commands: HashMap<u32, (OcPolicy, Vec<u32>, Vec<String>)>,
}

impl OptionalContent {
    /// OCG'nin görünür olup olmadığını döndürür.
    ///
    /// Bilinmeyen bir OCG görünür kabul edilir.
    pub fn is_ocg_visible(&self, number: u32) -> bool {
        self.visible.contains(&number)
    }

    /// OCMD'nin görünür olup olmadığını döndürür.
    ///
    /// Politika, üye grupların görünürlüğüne uygulanır. Üye grupların kendisi
    /// OCMD ise iç içe değerlendirme yapılır (döngüsel yapı sınırlıdır).
    ///
    /// `/VE` (visibility expression) desteklenir: OCMD `/VE` dizisi, mantıksal
    /// bir ifade içerir (`not`, `and`, `or` operatörleri). İfade, üye
    /// grupların görünürlük değerleriyle değerlendirilir.
    pub fn is_ocmd_visible(&self, number: u32) -> bool {
        self.evaluate(number, 0)
    }

    /// OCMD görünürlüğünü özyinelemeli değerlendirir.
    fn evaluate(&self, number: u32, depth: usize) -> bool {
        const MAX_DEPTH: usize = 8;
        if depth > MAX_DEPTH {
            return true;
        }
        let Some((policy, members, expression)) = self.commands.get(&number) else {
            // Bilinmeyen OCMD görünür kabul edilir.
            return true;
        };
        if members.is_empty() {
            return true;
        }
        // `/VE` (visibility expression) varsa öncelikli olarak değerlendirilir.
        if !expression.is_empty() {
            return self.evaluate_expression(expression, members, depth);
        }
        let states: Vec<bool> = members
            .iter()
            .map(|member| self.member_visible(*member, depth + 1))
            .collect();
        match policy {
            OcPolicy::AnyOn => states.iter().any(|visible| *visible),
            OcPolicy::AnyOff => states.iter().any(|visible| !*visible),
            OcPolicy::AllOn => states.iter().all(|visible| *visible),
            OcPolicy::AllOff => states.iter().all(|visible| !*visible),
        }
    }

    /// OCMD görünürlük ifadesini (`/VE`) değerlendirir.
    ///
    /// İfade bir postfix (ters Lehçe) dizisidir; operatörler `not`, `and`,
    /// `or` ve sabitler `tr` (true) / `fa` (false) ile `n` (n. üye,
    /// 0 tabanlı) şeklindedir.
    fn evaluate_expression(&self, expression: &[String], members: &[u32], depth: usize) -> bool {
        let mut stack: Vec<bool> = Vec::new();
        for token in expression {
            match token.as_str() {
                "tr" => stack.push(true),
                "fa" => stack.push(false),
                "not" => {
                    if let Some(value) = stack.pop() {
                        stack.push(!value);
                    }
                }
                "and" => {
                    if let (Some(a), Some(b)) = (stack.pop(), stack.pop()) {
                        stack.push(a && b);
                    }
                }
                "or" => {
                    if let (Some(a), Some(b)) = (stack.pop(), stack.pop()) {
                        stack.push(a || b);
                    }
                }
                name if name.starts_with('n') => {
                    if let Ok(index) = name[1..].parse::<usize>() {
                        if let Some(member) = members.get(index) {
                            stack.push(self.member_visible(*member, depth + 1));
                        } else {
                            stack.push(false);
                        }
                    }
                }
                _ => {}
            }
        }
        stack.pop().unwrap_or(true)
    }
    /// Üye grubun görünürlüğü (OCG veya OCMD olabilir).
    fn member_visible(&self, number: u32, depth: usize) -> bool {
        if self.commands.contains_key(&number) {
            self.evaluate(number, depth)
        } else {
            self.is_ocg_visible(number)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content() -> OptionalContent {
        let mut visible = HashSet::new();
        visible.insert(1);
        let mut commands = HashMap::new();
        // AnyOn: 1 veya 2 görünürse görünür.
        commands.insert(10, (OcPolicy::AnyOn, vec![1, 2], Vec::new()));
        // AllOn: 1 ve 2'nin ikisi de görünürse görünür.
        commands.insert(11, (OcPolicy::AllOn, vec![1, 2], Vec::new()));
        // AllOff: 1 ve 2'nin ikisi de gizliyse görünür.
        commands.insert(12, (OcPolicy::AllOff, vec![3, 4], Vec::new()));
        OptionalContent { visible, commands }
    }

    #[test]
    fn ocg_visibility_is_checked() {
        let state = content();
        assert!(state.is_ocg_visible(1));
        assert!(!state.is_ocg_visible(2));
    }

    #[test]
    fn ocmd_policies_are_applied() {
        let state = content();
        // AnyOn: 1 görünür → görünür.
        assert!(state.is_ocmd_visible(10));
        // AllOn: 2 gizli → görünmez.
        assert!(!state.is_ocmd_visible(11));
        // AllOff: 3 ve 4 gizli → görünür.
        assert!(state.is_ocmd_visible(12));
    }

    #[test]
    fn unknown_ocmd_is_visible() {
        let state = content();
        assert!(state.is_ocmd_visible(99));
    }
}
