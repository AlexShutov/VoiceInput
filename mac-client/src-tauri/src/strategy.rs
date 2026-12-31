use std::sync::Arc;

/// Источник питания MacBook (событие зарядки меняет стратегию микрофона).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerSource {
    Ac,
    Battery,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicWarmPolicy {
    AcOnly,
    Always,
    Never,
}

impl MicWarmPolicy {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "always" => Self::Always,
            "never" => Self::Never,
            _ => Self::AcOnly,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::AcOnly => "ac_only",
            Self::Always => "always",
            Self::Never => "never",
        }
    }
}

/// GoF Strategy: политика «тёплого/холодного» микрофона.
pub trait MicWarmStrategy: Send + Sync {
    fn name(&self) -> &'static str;
    fn is_warm(&self) -> bool;
    /// Сколько pre-roll отдать свежему потоку при данной стратегии.
    fn pre_roll_ms(&self, configured_pre_roll_ms: u32) -> u32;
}

#[derive(Debug, Clone, Copy)]
pub struct WarmMicStrategy {
    configured_pre_roll_ms: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct ColdMicStrategy;

impl WarmMicStrategy {
    pub fn new(configured_pre_roll_ms: u32) -> Self {
        Self {
            configured_pre_roll_ms,
        }
    }
}

impl MicWarmStrategy for WarmMicStrategy {
    fn name(&self) -> &'static str {
        "warm"
    }

    fn is_warm(&self) -> bool {
        true
    }

    fn pre_roll_ms(&self, configured_pre_roll_ms: u32) -> u32 {
        configured_pre_roll_ms.min(self.configured_pre_roll_ms)
    }
}

impl MicWarmStrategy for ColdMicStrategy {
    fn name(&self) -> &'static str {
        "cold"
    }

    fn is_warm(&self) -> bool {
        false
    }

    fn pre_roll_ms(&self, _configured_pre_roll_ms: u32) -> u32 {
        0
    }
}

/// Контекст стратегии: выбирает Warm/Cold по политике и питанию,
/// переключается по событию питания (зарядка подключена/отключена).
#[derive(Debug, Clone)]
pub struct MicStrategyContext {
    policy: MicWarmPolicy,
    power: PowerSource,
    configured_pre_roll_ms: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StrategyTransition {
    pub previous_warm: bool,
    pub current_warm: bool,
}

impl StrategyTransition {
    pub fn changed(self) -> bool {
        self.previous_warm != self.current_warm
    }
}

impl MicStrategyContext {
    pub fn new(policy: MicWarmPolicy, configured_pre_roll_ms: u32, power: PowerSource) -> Self {
        Self {
            policy,
            power,
            configured_pre_roll_ms,
        }
    }

    pub fn policy(&self) -> MicWarmPolicy {
        self.policy
    }

    pub fn power(&self) -> PowerSource {
        self.power
    }

    pub fn set_policy(&mut self, policy: MicWarmPolicy) {
        self.policy = policy;
    }

    pub fn is_warm(&self) -> bool {
        match self.policy {
            MicWarmPolicy::Always => true,
            MicWarmPolicy::Never => false,
            MicWarmPolicy::AcOnly => self.power == PowerSource::Ac,
        }
    }

    /// Применить событие питания; возвращает информацию о переходе для контроллера захвата.
    pub fn on_power_event(&mut self, power: PowerSource) -> StrategyTransition {
        let previous_warm = self.is_warm();
        self.power = power;
        StrategyTransition {
            previous_warm,
            current_warm: self.is_warm(),
        }
    }

    pub fn strategy(&self) -> Arc<dyn MicWarmStrategy> {
        if self.is_warm() {
            Arc::new(WarmMicStrategy::new(self.configured_pre_roll_ms))
        } else {
            Arc::new(ColdMicStrategy)
        }
    }

    pub fn pre_roll_ms(&self) -> u32 {
        let configured = self.configured_pre_roll_ms;
        match self.policy {
            MicWarmPolicy::Always => configured,
            MicWarmPolicy::Never => 0,
            MicWarmPolicy::AcOnly => self.strategy().pre_roll_ms(configured),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_only_policy_follows_power() {
        let mut ctx = MicStrategyContext::new(MicWarmPolicy::AcOnly, 250, PowerSource::Ac);
        assert!(ctx.is_warm());
        assert_eq!(ctx.pre_roll_ms(), 250);
        assert_eq!(ctx.strategy().name(), "warm");

        let tr = ctx.on_power_event(PowerSource::Battery);
        assert!(tr.changed());
        assert!(!ctx.is_warm());
        assert_eq!(ctx.pre_roll_ms(), 0);
        assert_eq!(ctx.strategy().name(), "cold");

        let tr = ctx.on_power_event(PowerSource::Battery);
        assert!(!tr.changed());
        let tr = ctx.on_power_event(PowerSource::Ac);
        assert!(tr.changed());
        assert!(ctx.is_warm());
    }

    #[test]
    fn always_and_never_policies() {
        let mut always = MicStrategyContext::new(MicWarmPolicy::Always, 250, PowerSource::Battery);
        assert!(always.is_warm());
        assert_eq!(always.pre_roll_ms(), 250);
        assert!(!always.on_power_event(PowerSource::Ac).changed());

        let mut never = MicStrategyContext::new(MicWarmPolicy::Never, 250, PowerSource::Ac);
        assert!(!never.is_warm());
        assert_eq!(never.pre_roll_ms(), 0);
        assert!(!never.on_power_event(PowerSource::Battery).changed());
    }

    #[test]
    fn strategy_trait_objects() {
        let warm: Arc<dyn MicWarmStrategy> = Arc::new(WarmMicStrategy::new(250));
        assert!(warm.is_warm());
        assert_eq!(warm.pre_roll_ms(100), 100);
        assert_eq!(warm.pre_roll_ms(900), 250);
        let cold: Arc<dyn MicWarmStrategy> = Arc::new(ColdMicStrategy);
        assert!(!cold.is_warm());
        assert_eq!(cold.pre_roll_ms(250), 0);
    }

    #[test]
    fn policy_parsing() {
        assert_eq!(MicWarmPolicy::parse("ac_only"), MicWarmPolicy::AcOnly);
        assert_eq!(MicWarmPolicy::parse("ALWAYS"), MicWarmPolicy::Always);
        assert_eq!(MicWarmPolicy::parse("never"), MicWarmPolicy::Never);
        assert_eq!(MicWarmPolicy::parse("bogus"), MicWarmPolicy::AcOnly);
        assert_eq!(MicWarmPolicy::AcOnly.as_str(), "ac_only");
    }
}
