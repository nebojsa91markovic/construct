package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.model.MemoryFact

internal fun decisionOf(fact: MemoryFact): PageDecision? {
    val text = fact.fields().text("text")
    val date = day(fact.fields().text("date"))?.toString() ?: storedDay(fact)
    return if (text.isEmpty()) null else PageDecision(fact.factId, text, date)
}

internal fun questionOf(fact: MemoryFact): PageQuestion? {
    val fields = fact.fields()
    val text = fields.text("text")
    return if (text.isEmpty()) {
        null
    } else {
        val asked = day(fields.text("asked_at"))?.toString() ?: storedDay(fact)
        PageQuestion(fact.factId, text, asked, fields.text("answer"))
    }
}

internal fun metricOf(fact: MemoryFact): PageMetric? {
    val fields = fact.fields()
    val label = fields.text("label")
    return if (label.isEmpty()) null else PageMetric(fact.factId, label, fields.text("value"), fields.text("note"))
}
