//! The billing module's texts (D-200).

platform::texts! {
    /// Problem detail (503, `POST /api/v1/checkout`): the chosen payment provider is not set up
    /// on this server. `provider` is its name (Payme, Click).
    provider_unavailable(provider) = "billing.provider-unavailable" {
        uz: "{provider} orqali toʻlov hozir mavjud emas.",
        ru: "Оплата через {provider} сейчас недоступна.",
        en: "Payment with {provider} is not available right now.",
    }
    /// Problem detail (503, the payment providers' callbacks): the provider is not set up on
    /// this server. `provider` is its name (Payme, Click).
    provider_not_configured(provider) = "billing.provider-not-configured" {
        uz: "Bu serverda {provider} sozlanmagan.",
        ru: "На этом сервере {provider} не настроен.",
        en: "{provider} is not set up on this server.",
    }
    /// Field message (`POST /api/v1/checkout`, `plan`): the free plan cannot be bought.
    free_plan_not_sold() = "billing.free-plan-not-sold" {
        uz: "Bepul tarifni sotib olib boʻlmaydi.",
        ru: "Бесплатный тариф не продаётся.",
        en: "The free plan cannot be bought.",
    }
    /// Field message (`POST /api/v1/checkout`, `period`): the plan has no price for this period.
    no_price_for_period() = "billing.no-price-for-period" {
        uz: "Bu tarif uchun bunday muddatga narx yoʻq.",
        ru: "У этого тарифа нет цены на такой срок.",
        en: "This plan has no price for this period.",
    }
    /// Field message (`POST /api/v1/checkout`, `Idempotency-Key`): the key was used for another
    /// purchase.
    idempotency_key_reused() = "billing.idempotency-key-reused" {
        uz: "Bu kalit boshqa xarid uchun ishlatilgan.",
        ru: "Этот ключ уже использован для другой покупки.",
        en: "This key was already used for a different purchase.",
    }
}
