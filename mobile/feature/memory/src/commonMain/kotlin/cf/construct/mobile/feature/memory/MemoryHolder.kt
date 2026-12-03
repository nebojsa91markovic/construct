package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.database.SyncRecord
import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryFacts
import cf.construct.mobile.core.model.MemoryLearned
import cf.construct.mobile.core.model.MemoryLink
import cf.construct.mobile.core.model.Outcome
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.datetime.TimeZone
import kotlin.time.Clock
import kotlin.time.Instant

/**
 * Watches the things of [construct] and turns what it gets, with the person's choice of space, tab and
 * search, into one [MemoryState]. It is plain common Kotlin with no Android type, so the Android screen and
 * the iPhone screen watch the same class.
 *
 * The things are a stream, so a change in the copy shows by itself. A [Construct] reports a failed read
 * as [Outcome.Failed] and goes on, so the holder does not catch: the failure shows beside the things
 * already on screen, and the next good read clears it. Call [refresh], [chooseSpace], [chooseKind] and
 * [search] and run [scope] on one thread, the main one: the newest watch wins because a refresh cancels the
 * watch before it, and that holds only without a second thread in between.
 *
 * @param scope where the watch runs; the screen's owner cancels it.
 * Days are cut as the computer cuts them: in the time zone it sent with the copy ([record]), or the phone's own
 * when the copy has none or one the phone does not know. The first good read opens Personal when Work has no tab
 * and Personal has one, as the computer's page does, unless the person chose a space before.
 *
 * @param record what the copy remembers: the computer's time zone.
 * @param now the time, for "overdue" and "2 h ago".
 * @param storage where [record] is read.
 */
class MemoryHolder(
    private val construct: Construct,
    private val scope: CoroutineScope,
    private val record: () -> SyncRecord,
    private val now: () -> Instant,
    private val storage: CoroutineDispatcher,
) {
    /** For Swift, which sees no default arguments: the clock of the phone, and the default dispatcher for storage. */
    constructor(construct: Construct, scope: CoroutineScope, record: () -> SyncRecord) :
        this(construct, scope, record, { Clock.System.now() }, Dispatchers.Default)

    /** For a holder with no copy behind it: the days are the phone's own, and nothing is read from storage. */
    constructor(construct: Construct, scope: CoroutineScope) :
        this(construct, scope, { SyncRecord() }, { Clock.System.now() }, Dispatchers.Unconfined)

    private var watching: Job? = null
    private var loading = true
    private var failure: String? = null
    private var facts: List<MemoryFact> = emptyList()
    private var book = Book(emptyList())
    private var links: List<MemoryLink> = emptyList()
    private var learned: List<MemoryLearned> = emptyList()

    /** The ids of the open pages, the newest last. */
    private var pages: List<String> = emptyList()
    private var space = MemorySpace.WORK
    private var chosenKind: String? = null
    private var searchText = ""
    private var spaceChosen = false
    private var opened = false
    private var zone: TimeZone = TimeZone.currentSystemDefault()
    private val mutableState = MutableStateFlow(MemoryState())
    val state: StateFlow<MemoryState> = mutableState.asStateFlow()

    init {
        refresh()
    }

    /**
     * Starts the watch again, to read at once. The things stay on screen while it runs, and a watch
     * still running is dropped, so the newest watch is the one that shows.
     */
    fun refresh() {
        watching?.cancel()
        loading = true
        failure = null
        publish()
        watching =
            scope.launch {
                construct.memoryFacts.collect { read ->
                    loading = false
                    when (read) {
                        is Outcome.Ok -> {
                            zone = zoneOf(remembered()?.zone)
                            facts = read.value.facts
                            book = Book(facts)
                            links = read.value.links
                            learned = read.value.learned
                            failure = null
                            openOnTheSpaceWithThings()
                        }

                        is Outcome.Failed -> {
                            failure = read.error
                        }
                    }
                    publish()
                }
            }
    }

    /** Shows Work or Personal, on the first tab it has; the search is cleared. */
    fun chooseSpace(space: MemorySpace) {
        spaceChosen = true
        this.space = space
        chosenKind = null
        searchText = ""
        publish()
    }

    /** Opens the tab of [kind] of the space, and clears the search. A kind the space has no tab for is ignored. */
    fun chooseKind(kind: String) {
        if (book.tabs(space).none { it.kind == kind }) return
        chosenKind = kind
        searchText = ""
        publish()
    }

    /** Lists the things of the open tab whose name holds [text], in any case. */
    fun search(text: String) {
        searchText = text
        publish()
    }

    /** Once, on the first good read: Personal when Work has no tab and Personal has one. */
    private fun openOnTheSpaceWithThings() {
        if (opened) return
        opened = true
        if (!spaceChosen && book.tabs(MemorySpace.WORK).isEmpty() && book.tabs(MemorySpace.PERSONAL).isNotEmpty()) {
            space = MemorySpace.PERSONAL
        }
    }

    /** What the copy remembers, or null when it cannot be read (a damaged file, a full disk). */
    @Suppress("TooGenericExceptionCaught")
    private suspend fun remembered(): SyncRecord? =
        try {
            withContext(storage) { record() }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
            null
        }

    /** Opens the page of the thing [id]; from a page it opens one over it. An id that is no thing is ignored. */
    fun openThing(id: String) {
        if (book.things.none { it.factId == id } || pages.lastOrNull() == id) return
        pages = pages + id
        publish()
    }

    /** Goes back one page, to the list from the first. Does nothing when no page is open. */
    fun back() {
        if (pages.isEmpty()) return
        pages = pages.dropLast(1)
        publish()
    }

    private fun publish() {
        // A page whose thing is gone (forgotten on the computer) closes; the other open pages stay.
        pages = pages.filter { id -> book.things.any { it.factId == id } }
        val page =
            pages.lastOrNull()?.let { id ->
                val thing = book.things.first { it.factId == id }
                thingPage(thing, MemoryFacts(facts, null, links, learned), now(), zone)
            }
        val tabs = book.tabs(space)
        // A chosen tab that is gone (its last thing was forgotten) gives way to the first one.
        val kind = tabs.firstOrNull { it.kind == chosenKind }?.kind ?: tabs.firstOrNull()?.kind
        val time = now()
        val rows =
            if (kind == null) {
                emptyList()
            } else {
                book.things(space, kind, searchText).map { book.row(it, time, zone) }
            }
        mutableState.value =
            MemoryState(
                loading = loading,
                facts = facts,
                failure = failure,
                space = space,
                tabs = tabs,
                kind = kind,
                search = searchText,
                rows = rows,
                nothingLearned = !loading && failure == null && book.things.isEmpty(),
                page = page,
            )
    }
}

/** A zone the phone does not know is the phone's own. */
private fun zoneOf(name: String?): TimeZone =
    name?.let { runCatching { TimeZone.of(it) }.getOrNull() } ?: TimeZone.currentSystemDefault()
