//! Payload packing for exports in parts: the bin packing in `writing.py` that groups compressed tar members into
//! as few payloads as fit the 19,900,000-byte cap, then evens them out.

/// One compressed member: its path and size in bytes.
#[derive(Debug, Clone)]
pub struct Item {
    pub path: String,
    pub weight: usize,
}

fn order(items: &mut [Item]) {
    items.sort_by(|a, b| b.weight.cmp(&a.weight).then_with(|| a.path.cmp(&b.path)));
}

/// `_repack_group_window`: fit the members of `groups` into one fewer group, or `None`.
fn repack_window(groups: &[Vec<Item>], sizes: &[usize], capacity: usize) -> Option<Vec<Vec<Item>>> {
    let target_count = groups.len().checked_sub(1)?;
    if target_count < 1 || sizes.iter().sum::<usize>() > target_count * capacity {
        return None;
    }
    let mut sources: Vec<Item> = groups.iter().flatten().cloned().collect();
    order(&mut sources);
    if sources.first().is_some_and(|s| s.weight > capacity) {
        return None;
    }
    let mut targets: Vec<Vec<Item>> = vec![Vec::new(); target_count];
    let mut remaining = vec![capacity; target_count];
    let mut nodes = 0usize;

    fn place(
        index: usize,
        sources: &[Item],
        targets: &mut Vec<Vec<Item>>,
        remaining: &mut Vec<usize>,
        nodes: &mut usize,
        capacity: usize,
    ) -> bool {
        *nodes += 1;
        if *nodes > 250_000 {
            return false;
        }
        if index == sources.len() {
            return true;
        }
        let weight = sources[index].weight;
        let mut tried: Vec<usize> = Vec::new();
        let mut by_room: Vec<usize> = (0..remaining.len()).collect();
        by_room.sort_by_key(|&g| remaining[g]);
        for group in by_room {
            let available = remaining[group];
            if available < weight || tried.contains(&available) {
                continue;
            }
            tried.push(available);
            targets[group].push(sources[index].clone());
            remaining[group] -= weight;
            if place(index + 1, sources, targets, remaining, nodes, capacity) {
                return true;
            }
            remaining[group] += weight;
            targets[group].pop();
            if available == capacity {
                break;
            }
        }
        false
    }

    if place(
        0,
        &sources,
        &mut targets,
        &mut remaining,
        &mut nodes,
        capacity,
    ) {
        return Some(targets.into_iter().filter(|g| !g.is_empty()).collect());
    }
    if target_count != 2 {
        return None;
    }
    // Two groups: a subset sum on coarse units, as Python does with big-integer bit sets.
    for quantum in [1024usize, 256] {
        let units = capacity / quantum;
        let scaled: Vec<usize> = sources.iter().map(|s| s.weight.div_ceil(quantum)).collect();
        let total: usize = scaled.iter().sum();
        if total > 2 * units {
            continue;
        }
        let words = (units + 1).div_ceil(64);
        let mut reachable = vec![0u64; words];
        reachable[0] = 1;
        let mask_bits = units + 1;
        let mut history = vec![reachable.clone()];
        for &weight in &scaled {
            let mut shifted = vec![0u64; words];
            let (word_shift, bit_shift) = (weight / 64, weight % 64);
            for i in (0..words).rev() {
                if i < word_shift {
                    continue;
                }
                let src = i - word_shift;
                let mut value = reachable[src] << bit_shift;
                if bit_shift > 0 && src > 0 {
                    value |= reachable[src - 1] >> (64 - bit_shift);
                }
                shifted[i] = value;
            }
            for i in 0..words {
                reachable[i] |= shifted[i];
            }
            let extra = words * 64 - mask_bits;
            if extra > 0 {
                reachable[words - 1] &= u64::MAX >> extra;
            }
            history.push(reachable.clone());
        }
        let bit = |set: &[u64], n: usize| set[n / 64] >> (n % 64) & 1 == 1;
        let lower = total.saturating_sub(units);
        let mid = (total / 2) as i64;
        let mut target = None;
        'search: for distance in 0..=units as i64 {
            for candidate in [mid - distance, mid + distance] {
                if candidate >= lower as i64
                    && candidate <= units as i64
                    && bit(&reachable, candidate as usize)
                {
                    target = Some(candidate as usize);
                    break 'search;
                }
            }
        }
        let Some(mut target) = target else { continue };
        let (mut first, mut second) = (Vec::new(), Vec::new());
        for index in (0..sources.len()).rev() {
            if bit(&history[index], target) {
                second.push(sources[index].clone());
            } else {
                first.push(sources[index].clone());
                target -= scaled[index];
            }
        }
        if !first.is_empty() && !second.is_empty() {
            return Some(vec![first, second]);
        }
    }
    None
}

/// Group members so each group's total stays within `budget`, as `write_bundles_and_manifest` does.
pub fn pack(items: &[Item], budget: usize) -> Vec<Vec<Item>> {
    let mut sorted = items.to_vec();
    order(&mut sorted);
    let mut groups: Vec<Vec<Item>> = Vec::new();
    let mut sizes: Vec<usize> = Vec::new();
    for item in sorted {
        let mut best: Option<(usize, usize)> = None;
        for (index, &size) in sizes.iter().enumerate() {
            if size + item.weight <= budget {
                let remaining = budget - size - item.weight;
                if best.map_or(true, |(_, r)| remaining < r) {
                    best = Some((index, remaining));
                }
            }
        }
        match best {
            Some((index, _)) => {
                sizes[index] += item.weight;
                groups[index].push(item);
            }
            None => {
                sizes.push(item.weight);
                groups.push(vec![item]);
            }
        }
    }
    let mut improved = true;
    while improved && groups.len() > 2 {
        improved = false;
        for window in 3..=groups.len().min(5) {
            let mut by_size: Vec<usize> = (0..groups.len()).collect();
            by_size.sort_by_key(|&i| sizes[i]);
            let selected: Vec<usize> = by_size[..window].to_vec();
            let window_groups: Vec<Vec<Item>> =
                selected.iter().map(|&i| groups[i].clone()).collect();
            let window_sizes: Vec<usize> = selected.iter().map(|&i| sizes[i]).collect();
            let Some(repacked) = repack_window(&window_groups, &window_sizes, budget) else {
                continue;
            };
            let retained: Vec<usize> = (0..groups.len())
                .filter(|i| !selected.contains(i))
                .collect();
            let mut new_groups: Vec<Vec<Item>> =
                retained.iter().map(|&i| groups[i].clone()).collect();
            let mut new_sizes: Vec<usize> = retained.iter().map(|&i| sizes[i]).collect();
            for group in repacked {
                new_sizes.push(group.iter().map(|s| s.weight).sum());
                new_groups.push(group);
            }
            groups = new_groups;
            sizes = new_sizes;
            improved = true;
            break;
        }
    }
    if groups.len() > 1 {
        loop {
            let light = (0..groups.len()).min_by_key(|&i| (sizes[i], i)).unwrap();
            let heavy = (0..groups.len())
                .max_by_key(|&i| (sizes[i], std::cmp::Reverse(i)))
                .unwrap();
            let gap = sizes[heavy] - sizes[light];
            if gap == 0 || groups[heavy].len() < 2 {
                break;
            }
            let pick = groups[heavy]
                .iter()
                .enumerate()
                .filter(|(_, s)| s.weight < gap)
                .min_by_key(|(i, s)| ((gap as i64 - 2 * s.weight as i64).abs(), *i))
                .map(|(i, _)| i);
            let Some(index) = pick else { break };
            let item = groups[heavy].remove(index);
            sizes[heavy] -= item.weight;
            sizes[light] += item.weight;
            groups[light].push(item);
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_fit_the_budget() {
        let items: Vec<Item> = (0..40)
            .map(|i| Item {
                path: format!("f{i:02}"),
                weight: 100 + i * 37,
            })
            .collect();
        let groups = pack(&items, 3000);
        let total: usize = items.iter().map(|i| i.weight).sum();
        assert!(groups
            .iter()
            .all(|g| g.iter().map(|i| i.weight).sum::<usize>() <= 3000));
        assert_eq!(groups.iter().flatten().count(), 40);
        assert!(groups.len() <= total.div_ceil(3000) + 1);
    }
}
