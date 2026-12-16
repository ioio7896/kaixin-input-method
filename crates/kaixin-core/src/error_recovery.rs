//! 错误恢复和降级策略
//! 确保输入法在遇到问题时仍能保持基本功能

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 错误恢复策略
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryStrategy {
    /// 立即重试
    RetryImmediately,
    /// 指数退避重试
    ExponentialBackoff,
    /// 降级到简化模式
    DegradeToSimpleMode,
    /// 跳过此次操作
    Skip,
}

/// 错误类型
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// IPC 通信失败
    IpcFailure,
    /// 词库加载失败
    LexiconLoadFailure,
    /// 缓存访问失败
    CacheFailure,
    /// 学习数据写入失败
    LearningWriteFailure,
    /// 超时
    Timeout,
    /// 资源不足
    ResourceExhausted,
}

/// 错误恢复管理器
pub struct ErrorRecoveryManager {
    /// 各类错误的失败计数
    failure_counts: Arc<[AtomicU64; 6]>,
    /// 是否处于降级模式
    degraded_mode: Arc<AtomicBool>,
    /// 降级模式开始时间
    degraded_since: Arc<Mutex<Option<Instant>>>,
    /// 配置
    config: RecoveryConfig,
}

/// 恢复配置
#[derive(Debug, Clone)]
pub struct RecoveryConfig {
    /// 触发降级的连续失败次数
    pub degrade_threshold: u64,
    /// 降级模式持续时间
    pub degrade_duration: Duration,
    /// 重试延迟基础时间
    pub retry_base_delay: Duration,
    /// 最大重试次数
    pub max_retries: u32,
}

impl Default for RecoveryConfig {
    fn default() -> Self {
        Self {
            degrade_threshold: 3,
            degrade_duration: Duration::from_secs(30),
            retry_base_delay: Duration::from_millis(100),
            max_retries: 3,
        }
    }
}

impl ErrorRecoveryManager {
    pub fn new(config: RecoveryConfig) -> Self {
        Self {
            failure_counts: Arc::new([
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
            ]),
            degraded_mode: Arc::new(AtomicBool::new(false)),
            degraded_since: Arc::new(Mutex::new(None)),
            config,
        }
    }

    /// 记录错误并返回恢复策略
    pub fn record_error(&self, kind: ErrorKind) -> RecoveryStrategy {
        let index = kind as usize;
        let count = self.failure_counts[index].fetch_add(1, Ordering::Relaxed) + 1;

        // 检查是否需要进入降级模式
        if count >= self.config.degrade_threshold {
            self.enter_degraded_mode();
            RecoveryStrategy::DegradeToSimpleMode
        } else if kind == ErrorKind::Timeout || kind == ErrorKind::ResourceExhausted {
            RecoveryStrategy::Skip
        } else {
            RecoveryStrategy::ExponentialBackoff
        }
    }

    /// 记录成功操作，重置失败计数
    pub fn record_success(&self, kind: ErrorKind) {
        let index = kind as usize;
        self.failure_counts[index].store(0, Ordering::Relaxed);

        // 检查是否可以退出降级模式
        self.try_exit_degraded_mode();
    }

    /// 进入降级模式
    fn enter_degraded_mode(&self) {
        if !self.degraded_mode.swap(true, Ordering::Release) {
            if let Ok(mut guard) = self.degraded_since.lock() {
                *guard = Some(Instant::now());
            }
            // log::warn!("进入降级模式：将使用简化功能以保证基本输入");
            crate::runtime_log::log_engine(
                crate::runtime_log::RuntimeLogLevel::Error,
                "degraded_mode_enter",
                "进入降级模式：将使用简化功能以保证基本输入",
            );
        }
    }

    /// 尝试退出降级模式
    fn try_exit_degraded_mode(&self) {
        if self.degraded_mode.load(Ordering::Acquire) {
            if let Ok(mut guard) = self.degraded_since.lock() {
                if let Some(since) = *guard {
                    if since.elapsed() >= self.config.degrade_duration {
                        // 检查所有错误计数是否都已清零
                        let all_clear = self
                            .failure_counts
                            .iter()
                            .all(|count| count.load(Ordering::Relaxed) == 0);

                        if all_clear {
                            self.degraded_mode.store(false, Ordering::Release);
                            *guard = None;
                            // log::info!("退出降级模式：恢复完整功能");
                            crate::runtime_log::log_engine(
                                crate::runtime_log::RuntimeLogLevel::Basic,
                                "degraded_mode_exit",
                                "退出降级模式：恢复完整功能",
                            );
                        }
                    }
                }
            }
        }
    }

    /// 检查是否处于降级模式
    pub fn is_degraded(&self) -> bool {
        self.degraded_mode.load(Ordering::Acquire)
    }

    /// 获取失败计数
    pub fn get_failure_count(&self, kind: ErrorKind) -> u64 {
        self.failure_counts[kind as usize].load(Ordering::Relaxed)
    }

    /// 计算重试延迟
    pub fn calculate_retry_delay(&self, attempt: u32) -> Duration {
        let multiplier = 2u64.pow(attempt.min(5));
        self.config.retry_base_delay * multiplier as u32
    }

    /// 执行带重试的操作
    pub fn with_retry<T, E, F>(&self, kind: ErrorKind, mut operation: F) -> Result<T, E>
    where
        F: FnMut() -> Result<T, E>,
    {
        let mut last_error = None;

        for attempt in 0..self.config.max_retries {
            match operation() {
                Ok(result) => {
                    self.record_success(kind);
                    return Ok(result);
                }
                Err(err) => {
                    last_error = Some(err);

                    if attempt < self.config.max_retries - 1 {
                        let delay = self.calculate_retry_delay(attempt);
                        std::thread::sleep(delay);
                    }
                }
            }
        }

        // 所有重试都失败
        self.record_error(kind);
        Err(last_error.unwrap())
    }

    /// 获取统计信息
    pub fn get_statistics(&self) -> RecoveryStatistics {
        RecoveryStatistics {
            ipc_failures: self.failure_counts[0].load(Ordering::Relaxed),
            lexicon_failures: self.failure_counts[1].load(Ordering::Relaxed),
            cache_failures: self.failure_counts[2].load(Ordering::Relaxed),
            learning_failures: self.failure_counts[3].load(Ordering::Relaxed),
            timeouts: self.failure_counts[4].load(Ordering::Relaxed),
            resource_exhausted: self.failure_counts[5].load(Ordering::Relaxed),
            is_degraded: self.is_degraded(),
        }
    }
}

/// 恢复统计信息
#[derive(Debug, Clone)]
pub struct RecoveryStatistics {
    pub ipc_failures: u64,
    pub lexicon_failures: u64,
    pub cache_failures: u64,
    pub learning_failures: u64,
    pub timeouts: u64,
    pub resource_exhausted: u64,
    pub is_degraded: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_error_recovery_basic() {
        let manager = ErrorRecoveryManager::new(RecoveryConfig {
            degrade_threshold: 2,
            degrade_duration: Duration::from_secs(1),
            retry_base_delay: Duration::from_millis(10),
            max_retries: 3,
        });

        // 第一次失败
        let strategy = manager.record_error(ErrorKind::IpcFailure);
        assert_eq!(strategy, RecoveryStrategy::ExponentialBackoff);
        assert!(!manager.is_degraded());

        // 第二次失败，触发降级
        let strategy = manager.record_error(ErrorKind::IpcFailure);
        assert_eq!(strategy, RecoveryStrategy::DegradeToSimpleMode);
        assert!(manager.is_degraded());

        // 成功后应重置计数
        manager.record_success(ErrorKind::IpcFailure);
        std::thread::sleep(Duration::from_secs(2));
        manager.try_exit_degraded_mode();
        assert!(!manager.is_degraded());
    }

    #[test]
    fn test_retry_with_backoff() {
        let manager = ErrorRecoveryManager::new(RecoveryConfig::default());

        let mut attempt_count = 0;
        let result = manager.with_retry(ErrorKind::CacheFailure, || {
            attempt_count += 1;
            if attempt_count < 3 {
                Err("temporary failure")
            } else {
                Ok("success")
            }
        });

        assert_eq!(result, Ok("success"));
        assert_eq!(attempt_count, 3);
    }
}
