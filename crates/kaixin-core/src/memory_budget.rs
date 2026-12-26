//! 内存预算管理器
//! 统一管理所有缓存的内存使用，实现动态调整

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

/// 内存预算管理器
pub struct MemoryBudgetManager {
    /// 总内存预算（字节）
    total_budget: AtomicUsize,
    /// 当前使用的内存（字节）
    current_usage: AtomicUsize,
    /// 统计信息
    stats: Arc<MemoryStats>,
}

#[derive(Debug, Clone)]
pub struct ComponentLimits {
    pub prefix_cache_mb: usize,
    pub lookup_cache_mb: usize,
    pub decode_cache_mb: usize,
    pub cold_lexicon_cache_mb: usize,
}

impl Default for ComponentLimits {
    fn default() -> Self {
        Self {
            prefix_cache_mb: 32,
            lookup_cache_mb: 64,
            decode_cache_mb: 24,
            cold_lexicon_cache_mb: 8,
        }
    }
}

#[derive(Debug)]
pub struct MemoryStats {
    allocations: AtomicU64,
    deallocations: AtomicU64,
    peak_usage: AtomicUsize,
    shrink_events: AtomicU64,
}

impl MemoryBudgetManager {
    pub fn new(total_budget_mb: usize) -> Self {
        Self {
            total_budget: AtomicUsize::new(total_budget_mb * 1024 * 1024),
            current_usage: AtomicUsize::new(0),
            stats: Arc::new(MemoryStats {
                allocations: AtomicU64::new(0),
                deallocations: AtomicU64::new(0),
                peak_usage: AtomicUsize::new(0),
                shrink_events: AtomicU64::new(0),
            }),
        }
    }

    /// 尝试分配内存
    pub fn try_allocate(&self, size: usize) -> Result<MemoryAllocation<'_>, MemoryError> {
        let mut current = self.current_usage.load(Ordering::Acquire);

        loop {
            let available = self.total_budget().saturating_sub(current);
            if size > available {
                return Err(MemoryError::BudgetExceeded {
                    requested: size,
                    available,
                });
            }

            let new_usage = current + size;
            match self.current_usage.compare_exchange_weak(
                current,
                new_usage,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    self.stats.allocations.fetch_add(1, Ordering::Relaxed);
                    self.stats
                        .peak_usage
                        .fetch_max(new_usage, Ordering::Relaxed);

                    return Ok(MemoryAllocation {
                        size,
                        manager: self,
                    });
                }
                Err(actual) => current = actual,
            }
        }
    }

    // Shared lookup payloads are charged once, even when held by both LRUs.
    // They are already allocated when admitted. Eviction enforces the soft limit.
    pub(crate) fn add_usage(&self, bytes: usize) {
        let used = self.current_usage.fetch_add(bytes, Ordering::AcqRel) + bytes;
        self.stats.allocations.fetch_add(1, Ordering::Relaxed);
        self.stats.peak_usage.fetch_max(used, Ordering::Relaxed);
    }

    pub(crate) fn sub_usage(&self, bytes: usize) {
        self.deallocate(bytes);
    }
    pub(crate) fn total_budget(&self) -> usize {
        self.total_budget.load(Ordering::Relaxed)
    }
    pub(crate) fn current_usage(&self) -> usize {
        self.current_usage.load(Ordering::Relaxed)
    }
    pub(crate) fn usage_percent(&self) -> usize {
        self.current_usage().saturating_mul(100) / self.total_budget().max(1)
    }
    pub(crate) fn should_reduce(&self, threshold: usize) -> bool {
        self.usage_percent() > threshold
    }

    /// 释放内存
    fn deallocate(&self, size: usize) {
        self.current_usage.fetch_sub(size, Ordering::Release);
        self.stats.deallocations.fetch_add(1, Ordering::Relaxed);
    }

    /// 获取当前使用率
    pub fn usage_ratio(&self) -> f64 {
        let current = self.current_usage.load(Ordering::Relaxed) as f64;
        let total = self.total_budget.load(Ordering::Relaxed) as f64;
        current / total.max(1.0)
    }

    /// 检查是否需要缩减缓存
    pub fn should_shrink(&self) -> bool {
        self.usage_ratio() > 0.85
    }

    /// 记录缩减事件
    pub fn record_shrink(&self) {
        self.stats.shrink_events.fetch_add(1, Ordering::Relaxed);
    }

    /// 动态调整预算
    pub fn adjust_budget(&self, new_budget_mb: usize) {
        self.total_budget
            .store(new_budget_mb * 1024 * 1024, Ordering::Release);
    }

    /// 获取统计信息
    pub fn get_stats(&self) -> MemoryBudgetStats {
        MemoryBudgetStats {
            total_budget_mb: self.total_budget.load(Ordering::Relaxed) / (1024 * 1024),
            current_usage_mb: self.current_usage.load(Ordering::Relaxed) / (1024 * 1024),
            peak_usage_mb: self.stats.peak_usage.load(Ordering::Relaxed) / (1024 * 1024),
            allocations: self.stats.allocations.load(Ordering::Relaxed),
            deallocations: self.stats.deallocations.load(Ordering::Relaxed),
            shrink_events: self.stats.shrink_events.load(Ordering::Relaxed),
        }
    }
}

/// 内存分配句柄（RAII）
pub struct MemoryAllocation<'a> {
    size: usize,
    manager: &'a MemoryBudgetManager,
}

impl<'a> Drop for MemoryAllocation<'a> {
    fn drop(&mut self) {
        self.manager.deallocate(self.size);
    }
}

#[derive(Debug, Clone)]
pub struct MemoryBudgetStats {
    pub total_budget_mb: usize,
    pub current_usage_mb: usize,
    pub peak_usage_mb: usize,
    pub allocations: u64,
    pub deallocations: u64,
    pub shrink_events: u64,
}

#[derive(Debug)]
pub enum MemoryError {
    BudgetExceeded { requested: usize, available: usize },
}

impl std::fmt::Display for MemoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MemoryError::BudgetExceeded {
                requested,
                available,
            } => {
                write!(
                    f,
                    "Memory budget exceeded: requested {} bytes, available {} bytes",
                    requested, available
                )
            }
        }
    }
}

impl std::error::Error for MemoryError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_memory_allocation() {
        let manager = MemoryBudgetManager::new(10); // 10 MB

        // 分配 5 MB
        let alloc1 = manager.try_allocate(5 * 1024 * 1024).unwrap();
        assert!(manager.usage_ratio() > 0.4 && manager.usage_ratio() < 0.6);

        // 分配 3 MB
        let alloc2 = manager.try_allocate(3 * 1024 * 1024).unwrap();
        assert!(manager.usage_ratio() > 0.7);

        // 尝试分配超出预算
        let result = manager.try_allocate(5 * 1024 * 1024);
        assert!(result.is_err());

        // 释放第一个分配
        drop(alloc1);
        assert!(manager.usage_ratio() < 0.5);

        // 现在可以分配
        let _alloc3 = manager.try_allocate(4 * 1024 * 1024).unwrap();
    }

    #[test]
    fn shrinking_below_active_usage_does_not_wrap() {
        let m = MemoryBudgetManager::new(4);
        let _held = m.try_allocate(3 * 1024 * 1024).unwrap();
        m.adjust_budget(1);
        assert!(matches!(
            m.try_allocate(1),
            Err(MemoryError::BudgetExceeded { available: 0, .. })
        ));
    }

    #[test]
    fn test_should_shrink() {
        let manager = MemoryBudgetManager::new(10);
        assert!(!manager.should_shrink());

        let _alloc = manager.try_allocate(9 * 1024 * 1024).unwrap();
        assert!(manager.should_shrink());
    }
}
