use std::collections::{HashSet, VecDeque};

pub fn cosine_distance(a: &[f32], b: &[f32]) -> f32 {
    let mut dot = 0.0f32;
    let mut norm_a = 0.0f32;
    let mut norm_b = 0.0f32;

    for i in 0..a.len() {
        dot += a[i] * b[i];
        norm_a += a[i] * a[i];
        norm_b += b[i] * b[i];
    }

    let denom = (norm_a.sqrt() * norm_b.sqrt()).max(1e-10);
    1.0 - (dot / denom)
}

pub fn dbscan_clustering(embeddings: &[Vec<f32>], eps: f32, min_samples: usize) -> Vec<i32> {
    let n = embeddings.len();
    if n == 0 {
        return Vec::new();
    }

    // Compute pairwise distance matrix
    let mut dist_matrix = vec![vec![0.0f32; n]; n];
    for i in 0..n {
        for j in (i + 1)..n {
            let d = cosine_distance(&embeddings[i], &embeddings[j]);
            dist_matrix[i][j] = d;
            dist_matrix[j][i] = d;
        }
    }

    let mut labels = vec![-1i32; n];
    let mut cluster_id = 0i32;

    for i in 0..n {
        if labels[i] != -1 {
            continue;
        }

        let neighbors: Vec<usize> = (0..n).filter(|&j| dist_matrix[i][j] < eps).collect();
        if neighbors.len() < min_samples {
            continue;
        }

        labels[i] = cluster_id;

        let mut queue: VecDeque<usize> = neighbors.into_iter().collect();
        let mut visited: HashSet<usize> = HashSet::new();
        visited.insert(i);

        while let Some(current) = queue.pop_front() {
            if labels[current] == -1 {
                labels[current] = cluster_id;
            }

            if visited.contains(&current) {
                continue;
            }
            visited.insert(current);

            let cur_neighbors: Vec<usize> = (0..n).filter(|&j| dist_matrix[current][j] < eps).collect();
            if cur_neighbors.len() >= min_samples {
                for neighbor in cur_neighbors {
                    if labels[neighbor] == -1 && !visited.contains(&neighbor) {
                        queue.push_back(neighbor);
                    }
                }
            }
        }

        cluster_id += 1;
    }

    labels
}
