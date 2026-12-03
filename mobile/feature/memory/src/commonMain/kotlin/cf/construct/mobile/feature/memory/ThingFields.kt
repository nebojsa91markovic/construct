package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.model.MemoryFact
import kotlinx.datetime.LocalDate
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull

private const val DATE_LENGTH = 10

/** The text or number a field holds; a missing field, a JSON null and an object or array hold none. */
internal fun JsonElement?.scalar(): String {
    val field = this as? JsonPrimitive ?: return ""
    // A JSON null has the content "null": it is no text.
    return if (field.isString || field.content != "null") field.content else ""
}

internal fun JsonObject?.text(key: String): String = this?.get(key).scalar()

/** Whether the item is done: only a JSON `true`, as on the computer, not the text "true". */
internal fun MemoryFact.isDone(): Boolean =
    (fields()?.get("done") as? JsonPrimitive)?.takeIf { !it.isString }?.booleanOrNull == true

internal fun MemoryFact.fields(): JsonObject? = value as? JsonObject

/** A day written `YYYY-MM-DD`; null for anything else, a day that does not exist included. */
internal fun day(text: String): LocalDate? = runCatching { LocalDate.parse(text) }.getOrNull()

internal fun storedDay(fact: MemoryFact): String = fact.storedAt.take(DATE_LENGTH)

internal fun MemoryFact.summaryText(): String = fields().text("summary").ifEmpty { fields().text("description") }
