// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

package com.ialto.apdustudio.link

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.ReceiveChannel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.withTimeoutOrNull

/**
 * What a link asks of the reader (phone-link.md §5.3, §8 to §10), on one thread: the reader's and
 * the card's news, in order, and the requests.
 */
interface LinkReader {
    /** Whether the app is on the screen: the phone links again by itself only then (§11.3). */
    val foreground: StateFlow<Boolean>

    /**
     * Calls [listener] at once with `reader`, then with `card` if a card is found (cause
     * `arrived`, §8.2), and after that with each `reader` and `card` message, until the function
     * returned is called.
     */
    fun attach(listener: (Message) -> Unit): () -> Unit

    /** Runs [command] (§9.1). The `card` and `reader` messages it brings go out before it returns. */
    suspend fun command(command: Command): Response

    /** Activates the card again (§10.2). */
    suspend fun reset(reset: Reset): Response

    /** Interrupts the command in flight, if any (§9.4). */
    fun cancel()
}

/**
 * One link, from the PC's `hello` or `paired` to its end (§5.3, §9, §11): the reader's news and
 * the responses go out in order, one request at a time; `ping` is answered at once, even during
 * a command; 12 s with nothing from the PC end the link. Runs on one thread, with [reader].
 */
internal class LinkSession(
    private val connection: Connection,
    private val reader: LinkReader,
    /** Where requests run: a command goes on to its end after its link has ended (§11.2). */
    private val requests: CoroutineScope,
    /** Milliseconds, never set back. */
    private val monotonic: () -> Long,
    /** The link's commands, for the phone's screen (§9.5). */
    private val log: MutableStateFlow<LinkLog> = MutableStateFlow(LinkLog()),
) {
    /** How a link ended. */
    sealed interface End {
        /** The PC's `bye`. */
        data class Bye(val reason: ByeReason) : End

        /** The PC's `error`. */
        data class Error(val error: ErrorMessage) : End

        /** The connection failed, or the PC closed it. */
        data class Failed(val failure: LinkFailure) : End

        /**
         * The PC sent something this phone doesn't read; [why] went in `error` `protocol`.
         * [crossed]: a request while another awaited its response.
         */
        data class Protocol(val why: String, val crossed: Boolean = false) : End

        /** 12 s with nothing from the PC: `bye` `silent` went (§11.1). */
        data object Silent : End

        /** This phone ended it: Stop, or Forget, with [reason] in its `bye` (§11.2). */
        data class Ended(val reason: ByeReason) : End
    }

    /** A request that awaits its response. */
    private class Pending(val id: Long, val kind: String, val sinceMs: Long)

    private val ends = Channel<ByeReason>(Channel.CONFLATED)
    private val outbox = Channel<Message>(Channel.UNLIMITED)
    private var pending: Pending? = null

    /** The request that ran last, which the next link waits for (§11.2). */
    var running: Job? = null
        private set

    /** The link ended, otherwise than by this phone, while a command awaited its response: whether the card received it isn't known. */
    var commandUnanswered = false
        private set

    /** Ends the link from this phone, with [reason] in its `bye`. */
    fun end(reason: ByeReason) {
        ends.trySend(reason)
    }

    suspend fun run(): End = try {
        coroutineScope {
            val inbox = Channel<Any>(Channel.UNLIMITED)
            val detach = reader.attach { outbox.trySend(it) }
            val sending = launch {
                try {
                    for (message in outbox) connection.send(message)
                } catch (e: LinkFailure) {
                    inbox.trySend(e)
                }
            }
            val receiving = launch {
                try {
                    while (true) inbox.send(connection.receive())
                } catch (e: LinkFailure) {
                    inbox.trySend(e)
                } catch (e: ProtocolException) {
                    inbox.trySend(e)
                }
            }
            val end = try {
                listen(inbox)
            } finally {
                detach()
            }
            commandUnanswered = end !is End.Ended && pending?.kind == "command"
            lastWords(end)
            outbox.close()
            withTimeoutOrNull(LAST_WORDS_MS) { sending.join() }
            connection.close()
            receiving.cancel()
            sending.cancel()
            end
        }
    } finally {
        connection.close()
    }

    private suspend fun listen(inbox: ReceiveChannel<Any>): End {
        var heard = monotonic()
        while (true) {
            val left = heard + SILENCE_MS - monotonic()
            val event = if (left <= 0) {
                null
            } else {
                withTimeoutOrNull(left) {
                    select<Any> {
                        inbox.onReceive { it }
                        ends.onReceive { End.Ended(it) }
                    }
                }
            } ?: return End.Silent
            when (event) {
                is End.Ended -> return event
                is LinkFailure -> return End.Failed(event)
                is ProtocolException -> return End.Protocol(event.message ?: "A line this app doesn’t read.")
                is Message -> {
                    heard = monotonic()
                    handle(event)?.let { return it }
                }
            }
        }
    }

    /** A message of the PC on the link (§6.2); its end, if it ends it. */
    private fun handle(message: Message): End? = when (message) {
        is Command -> request(message.id, "command", message) { reader.command(message) }
        is Reset -> request(message.id, "reset") { reader.reset(message) }
        is Cancel -> {
            // A cancel that crossed its command's response is ignored (§9.4).
            val waiting = pending
            if (waiting != null && waiting.id == message.id && waiting.kind == "command") reader.cancel()
            null
        }
        // Shown with the exchange in the faceplate; one whose id is unknown is ignored (§9.1).
        is Meaning -> {
            log.update { it.meant(message, monotonic()) }
            null
        }
        is Ping -> {
            outbox.trySend(Pong)
            null
        }
        is Bye -> End.Bye(message.reason)
        is ErrorMessage -> End.Error(message)
        else -> End.Protocol("A message of type ${message.type} on a link.")
    }

    /** Starts a request, unless another awaits its response: then the link ends (§5.3). */
    private fun request(id: Long, kind: String, command: Command? = null, work: suspend () -> Response): End? {
        pending?.let { return End.Protocol("$kind $id came while ${it.kind} ${it.id} is in flight.", crossed = true) }
        val started = Pending(id, kind, monotonic())
        // Before the work starts: a command the phone answers itself ends at once.
        command?.let { log.update { l -> l.sent(it, started.sinceMs) } }
        pending = started
        running = requests.launch {
            val response = try {
                work()
            } catch (e: CancellationException) {
                throw e
            } catch (e: RuntimeException) {
                // A fault of this app's: the request failed, and the link goes on.
                Response(id, Outcome.FAILED, null, 0)
            }
            // The reader's news went out first, through the same box (§5.3).
            if (pending === started) {
                pending = null
                answered(response)
            }
        }
        return null
    }

    private fun answered(response: Response) {
        log.update { it.answered(response, monotonic()) }
        outbox.trySend(response)
    }

    /** What this phone says last: a Stop's `interrupted` and `bye`, `bye` `silent`, or `error` (§9.4, §11). */
    private fun lastWords(end: End) {
        when (end) {
            is End.Ended -> {
                val waiting = pending
                pending = null
                if (waiting != null && waiting.kind == "command") {
                    // Stop answers at once, without waiting for the card (§11.2).
                    reader.cancel()
                    answered(Response(waiting.id, Outcome.INTERRUPTED, null, (monotonic() - waiting.sinceMs) * 1000))
                }
                outbox.trySend(Bye(end.reason))
            }
            End.Silent -> outbox.trySend(Bye(ByeReason.SILENT))
            is End.Protocol -> outbox.trySend(ErrorMessage(ErrorCode.PROTOCOL, LinkText.cut(end.why, 500)))
            else -> Unit
        }
    }

    companion object {
        /** A link on which nothing came for this long ends (§11.1). */
        const val SILENCE_MS = 12_000L

        /** At most this long to send the last messages on a link that ends. */
        const val LAST_WORDS_MS = 1_000L
    }
}
