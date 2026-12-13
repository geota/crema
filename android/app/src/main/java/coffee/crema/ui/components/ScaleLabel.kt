package coffee.crema.ui.components

/** A scale's short id (#665): the last four of its address ("…4F21"), so two
 *  scales of the same model tell apart. */
fun shortScaleId(address: String?): String? =
    address?.filter { it.isLetterOrDigit() }?.takeLast(4)?.uppercase()?.let { "…$it" }

/** "Skale II · …4F21": a scale's name and short id. */
fun scaleLabel(name: String?, address: String?): String =
    listOfNotNull(name?.takeIf { it.isNotBlank() } ?: "Scale", shortScaleId(address)).joinToString(" · ")
