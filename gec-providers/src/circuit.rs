//! 简易熔断器（与 gec-core 的 `circuit` 同源实现）。
//!
//! 独立一份而不是依赖 gec-core：providers 层刻意不碰检测内核
//! （打分口径 / 坐标系零耦合），且各端点熔断器必须按实例独立持有。
//! 三态 closed / open / half-open：连续失败达阈值跳闸，冷却到期放探测请求。

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug)]
pub struct CircuitBreaker {
    /// 连续失败计数（成功即清零）
    failures: AtomicU64,
    /// 跳闸时间戳（epoch 毫秒）；0 = 未跳闸
    opened_at: AtomicU64,
    /// 连续失败多少次后跳闸
    threshold: u64,
    /// 跳闸冷却时长（毫秒）
    cooldown_ms: u64,
}

impl CircuitBreaker {
    /// 创建熔断器：连续失败 `threshold` 次跳闸，冷却 `cooldown`
    pub fn new(threshold: u64, cooldown: Duration) -> Self {
        Self {
            failures: AtomicU64::new(0),
            opened_at: AtomicU64::new(0),
            threshold: threshold.max(1),
            cooldown_ms: cooldown.as_millis().min(u64::MAX as u128) as u64,
        }
    }

    /// 是否放行请求：`false` = 已跳闸且冷却未到期（调用方应立即失败）
    pub fn allow_request(&self) -> bool {
        let opened = self.opened_at.load(Ordering::Acquire);
        if opened == 0 {
            return true;
        }
        now_ms().saturating_sub(opened) >= self.cooldown_ms
    }

    /// 上报成功：重置失败计数并闭合
    pub fn on_success(&self) {
        self.failures.store(0, Ordering::Release);
        self.opened_at.store(0, Ordering::Release);
    }

    /// 上报失败：连续失败达阈值时跳闸（冷却 `cooldown`）
    pub fn on_failure(&self) {
        let n = self.failures.fetch_add(1, Ordering::AcqRel) + 1;
        if n >= self.threshold {
            self.opened_at.store(now_ms(), Ordering::Release);
        }
    }

    /// 当前状态名（端点管理页展示用）：`closed` / `open` / `half-open`
    pub fn state_name(&self) -> &'static str {
        let opened = self.opened_at.load(Ordering::Acquire);
        if opened == 0 {
            "closed"
        } else if now_ms().saturating_sub(opened) >= self.cooldown_ms {
            "half-open"
        } else {
            "open"
        }
    }
}

impl Default for CircuitBreaker {
    /// 缺省：连续失败 3 次跳闸，冷却 30s
    fn default() -> Self {
        Self::new(3, Duration::from_secs(30))
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trips_and_recovers() {
        let b = CircuitBreaker::new(2, Duration::from_millis(30));
        assert_eq!(b.state_name(), "closed");
        b.on_failure();
        b.on_failure();
        assert!(!b.allow_request());
        assert_eq!(b.state_name(), "open");
        std::thread::sleep(Duration::from_millis(40));
        assert!(b.allow_request(), "冷却到期应放行探测");
        assert_eq!(b.state_name(), "half-open");
        b.on_success();
        assert_eq!(b.state_name(), "closed");
    }
}
