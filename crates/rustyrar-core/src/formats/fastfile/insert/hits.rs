//! As partes do corpo em que um tiro acerta. O jogo guarda uma para cada osso de um modelo, e o Linker as lê de uma
//! tabela: sem ela, um personagem perde todas, e um tiro na cabeça vale como outro qualquer.
use super::*;
use std::collections::BTreeMap;

const PARTS: [&str; 19] = [
    "none", "helmet", "head", "neck", "torso_upper", "torso_lower", "right_arm_upper", "left_arm_upper", "right_arm_lower", "left_arm_lower", "right_hand", "left_hand", "right_leg_upper", "left_leg_upper",
    "right_leg_lower", "left_leg_lower", "right_foot", "left_foot", "gun",
];
/// O BO2 tem o meio do corpo a mais, no lugar 5.
const MIDDLE: (usize, &str) = (5, "torso_mid");

/// Os ossos do corpo que os jogos classificam. Os que não estão aqui seguem o osso de cima.
const BODY: [(&str, &str); 21] = [
    ("j_helmet", "helmet"), ("j_head", "head"), ("j_neck", "neck"), ("j_clavicle_le", "torso_upper"), ("j_clavicle_ri", "torso_upper"), ("j_spineupper", "torso_upper"), ("j_mainroot", "torso_lower"),
    ("j_shoulder_ri", "right_arm_upper"), ("j_shoulder_le", "left_arm_upper"), ("j_elbow_ri", "right_arm_lower"), ("j_elbow_le", "left_arm_lower"), ("j_wrist_ri", "right_hand"), ("j_wrist_le", "left_hand"),
    ("j_hip_ri", "right_leg_upper"), ("j_hip_le", "left_leg_upper"), ("j_knee_ri", "right_leg_lower"), ("j_knee_le", "left_leg_lower"), ("j_ankle_ri", "right_foot"), ("j_ankle_le", "left_foot"),
    ("tag_weapon_left", "gun"), ("tag_weapon_right", "gun"),
];

fn part(game: ff::Game, n: i64) -> Option<&'static str> {
    let n = usize::try_from(n).ok()?;
    match n.checked_sub(usize::from(game == ff::Game::BlackOps2 && n > MIDDLE.0)) {
        Some(_) if game == ff::Game::BlackOps2 && n == MIDDLE.0 => Some(MIDDLE.1),
        at => PARTS.get(at?).copied(),
    }
}

/// A tabela para montar modelos no lugar dos itens `old`: cada osso continua com a parte que tem neles.
pub(super) fn table(zone: &Zone, old: &[usize]) -> String {
    let mut found: BTreeMap<String, BTreeMap<&str, usize>> = BTreeMap::new();
    for &i in old {
        let root = zone.root(i);
        let number = |path: &str| zone.go(root, path).map_or(0, |s| zone.number(s));
        let bones: Vec<(String, i64)> = (0..number("numBones")).filter_map(|b| Some((zone.script(zone.go(root, &format!("boneNames[{b}]"))?).to_lowercase(), number(&format!("partClassification[{b}]"))))).collect();
        // Numa arma ou num objeto, nenhum osso é parte de um corpo.
        if bones.iter().any(|b| b.1 != 0) {
            for (name, n) in bones {
                if let Some(p) = part(zone.game, n) {
                    *found.entry(name).or_default().entry(p).or_default() += 1;
                }
            }
        }
    }
    let known = BODY.iter().filter(|b| !found.contains_key(b.0)).map(|b| (b.0.to_owned(), b.1)).collect::<Vec<_>>();
    let most = found.iter().filter_map(|(name, all)| Some((name.clone(), *all.iter().max_by_key(|p| p.1)?.0)));
    most.chain(known).map(|(bone, p)| format!("{bone},{p}\r\n")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_partes_de_cada_jogo() {
        use ff::Game::*;
        let all = |g| (0..21).filter_map(|n| part(g, n)).collect::<Vec<_>>();
        assert_eq!((all(WorldAtWar).len(), all(BlackOps).len(), all(BlackOps2).len()), (19, 19, 20));
        // O BO2 tem uma parte a mais no meio, e as outras andam uma casa.
        assert_eq!((part(BlackOps, 6), part(BlackOps2, 6), part(BlackOps2, 7), part(BlackOps2, 5)), (Some("right_arm_upper"), Some("torso_lower"), Some("right_arm_upper"), Some("torso_mid")));
        assert_eq!((part(BlackOps, 2), part(BlackOps2, 2), part(BlackOps, 18), part(BlackOps2, 19), part(WorldAtWar, -1)), (Some("head"), Some("head"), Some("gun"), Some("gun"), None));
        assert!(BODY.iter().all(|b| PARTS.contains(&b.1)));
    }
}
