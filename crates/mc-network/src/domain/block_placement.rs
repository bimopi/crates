/// Cómo orienta la cara pulsada el estado del bloque colocado, como 26.3.
pub enum Orientation {
    /// Bloque con `axis`: x, y, z.
    Axis([i32; 3]),
    /// Escaleras: `facing` (norte, este, sur, oeste) + `half` (abajo, arriba).
    /// Índice: `facing * 2 + half`.
    Stairs([i32; 8]),
    /// Losa: media losa abajo y arriba.
    Slab { bottom: i32, top: i32 },
    /// `facing` horizontal opuesto al jugador (norte, este, sur, oeste).
    Facing([i32; 4]),
    /// Antorcha: de pie y de pared (norte, este, sur, oeste).
    Torch { floor: i32, wall: [i32; 4] },
}

/// Orientación de un objeto colocable. Sólo están los que no usan el estado por defecto.
pub struct Placeable {
    pub item_id: i32,
    pub default_state: i32,
    pub orientation: Orientation,
}

/// La tabla está ordenada por `item_id` para poder buscarla con bisección.
pub const PLACEABLES: &[Placeable] = &[
    Placeable { item_id: 9, default_state: 33774, orientation: Orientation::Axis([33773, 33774, 33775]) },
    Placeable { item_id: 14, default_state: 26813, orientation: Orientation::Slab { bottom: 26813, top: 26811 } },
    Placeable { item_id: 15, default_state: 26827, orientation: Orientation::Stairs([26827, 26817, 26887, 26877, 26847, 26837, 26867, 26857]) },
    Placeable { item_id: 19, default_state: 27224, orientation: Orientation::Slab { bottom: 27224, top: 27222 } },
    Placeable { item_id: 20, default_state: 27238, orientation: Orientation::Stairs([27238, 27228, 27298, 27288, 27258, 27248, 27278, 27268]) },
    Placeable { item_id: 23, default_state: 27636, orientation: Orientation::Slab { bottom: 27636, top: 27634 } },
    Placeable { item_id: 24, default_state: 27650, orientation: Orientation::Stairs([27650, 27640, 27710, 27700, 27670, 27660, 27690, 27680]) },
    Placeable { item_id: 29, default_state: 28053, orientation: Orientation::Slab { bottom: 28053, top: 28051 } },
    Placeable { item_id: 30, default_state: 28067, orientation: Orientation::Stairs([28067, 28057, 28127, 28117, 28087, 28077, 28107, 28097]) },
    Placeable { item_id: 33, default_state: 28464, orientation: Orientation::Slab { bottom: 28464, top: 28462 } },
    Placeable { item_id: 34, default_state: 28478, orientation: Orientation::Stairs([28478, 28468, 28538, 28528, 28498, 28488, 28518, 28508]) },
    Placeable { item_id: 37, default_state: 28875, orientation: Orientation::Slab { bottom: 28875, top: 28873 } },
    Placeable { item_id: 38, default_state: 28889, orientation: Orientation::Stairs([28889, 28879, 28949, 28939, 28909, 28899, 28929, 28919]) },
    Placeable { item_id: 42, default_state: 29287, orientation: Orientation::Slab { bottom: 29287, top: 29285 } },
    Placeable { item_id: 43, default_state: 29301, orientation: Orientation::Stairs([29301, 29291, 29361, 29351, 29321, 29311, 29341, 29331]) },
    Placeable { item_id: 46, default_state: 29698, orientation: Orientation::Slab { bottom: 29698, top: 29696 } },
    Placeable { item_id: 47, default_state: 29712, orientation: Orientation::Stairs([29712, 29702, 29772, 29762, 29732, 29722, 29752, 29742]) },
    Placeable { item_id: 50, default_state: 30109, orientation: Orientation::Slab { bottom: 30109, top: 30107 } },
    Placeable { item_id: 51, default_state: 30123, orientation: Orientation::Stairs([30123, 30113, 30183, 30173, 30143, 30133, 30163, 30153]) },
    Placeable { item_id: 148, default_state: 31176, orientation: Orientation::Stairs([31176, 31166, 31236, 31226, 31196, 31186, 31216, 31206]) },
    Placeable { item_id: 149, default_state: 31256, orientation: Orientation::Stairs([31256, 31246, 31316, 31306, 31276, 31266, 31296, 31286]) },
    Placeable { item_id: 150, default_state: 31336, orientation: Orientation::Stairs([31336, 31326, 31396, 31386, 31356, 31346, 31376, 31366]) },
    Placeable { item_id: 151, default_state: 31416, orientation: Orientation::Stairs([31416, 31406, 31476, 31466, 31436, 31426, 31456, 31446]) },
    Placeable { item_id: 152, default_state: 31496, orientation: Orientation::Stairs([31496, 31486, 31556, 31546, 31516, 31506, 31536, 31526]) },
    Placeable { item_id: 153, default_state: 31576, orientation: Orientation::Stairs([31576, 31566, 31636, 31626, 31596, 31586, 31616, 31606]) },
    Placeable { item_id: 154, default_state: 31656, orientation: Orientation::Stairs([31656, 31646, 31716, 31706, 31676, 31666, 31696, 31686]) },
    Placeable { item_id: 155, default_state: 31736, orientation: Orientation::Stairs([31736, 31726, 31796, 31786, 31756, 31746, 31776, 31766]) },
    Placeable { item_id: 156, default_state: 31808, orientation: Orientation::Slab { bottom: 31808, top: 31806 } },
    Placeable { item_id: 157, default_state: 31814, orientation: Orientation::Slab { bottom: 31814, top: 31812 } },
    Placeable { item_id: 158, default_state: 31820, orientation: Orientation::Slab { bottom: 31820, top: 31818 } },
    Placeable { item_id: 159, default_state: 31826, orientation: Orientation::Slab { bottom: 31826, top: 31824 } },
    Placeable { item_id: 160, default_state: 31832, orientation: Orientation::Slab { bottom: 31832, top: 31830 } },
    Placeable { item_id: 161, default_state: 31838, orientation: Orientation::Slab { bottom: 31838, top: 31836 } },
    Placeable { item_id: 162, default_state: 31844, orientation: Orientation::Slab { bottom: 31844, top: 31842 } },
    Placeable { item_id: 163, default_state: 31850, orientation: Orientation::Slab { bottom: 31850, top: 31848 } },
    Placeable { item_id: 164, default_state: 140, orientation: Orientation::Axis([139, 140, 141]) },
    Placeable { item_id: 165, default_state: 143, orientation: Orientation::Axis([142, 143, 144]) },
    Placeable { item_id: 166, default_state: 146, orientation: Orientation::Axis([145, 146, 147]) },
    Placeable { item_id: 167, default_state: 149, orientation: Orientation::Axis([148, 149, 150]) },
    Placeable { item_id: 168, default_state: 152, orientation: Orientation::Axis([151, 152, 153]) },
    Placeable { item_id: 169, default_state: 155, orientation: Orientation::Axis([154, 155, 156]) },
    Placeable { item_id: 170, default_state: 161, orientation: Orientation::Axis([160, 161, 162]) },
    Placeable { item_id: 171, default_state: 158, orientation: Orientation::Axis([157, 158, 159]) },
    Placeable { item_id: 172, default_state: 164, orientation: Orientation::Axis([163, 164, 165]) },
    Placeable { item_id: 173, default_state: 167, orientation: Orientation::Axis([166, 167, 168]) },
    Placeable { item_id: 175, default_state: 172, orientation: Orientation::Axis([171, 172, 173]) },
    Placeable { item_id: 176, default_state: 24320, orientation: Orientation::Axis([24319, 24320, 24321]) },
    Placeable { item_id: 177, default_state: 24303, orientation: Orientation::Axis([24302, 24303, 24304]) },
    Placeable { item_id: 178, default_state: 175, orientation: Orientation::Axis([174, 175, 176]) },
    Placeable { item_id: 179, default_state: 199, orientation: Orientation::Axis([198, 199, 200]) },
    Placeable { item_id: 180, default_state: 178, orientation: Orientation::Axis([177, 178, 179]) },
    Placeable { item_id: 181, default_state: 181, orientation: Orientation::Axis([180, 181, 182]) },
    Placeable { item_id: 182, default_state: 184, orientation: Orientation::Axis([183, 184, 185]) },
    Placeable { item_id: 183, default_state: 187, orientation: Orientation::Axis([186, 187, 188]) },
    Placeable { item_id: 184, default_state: 190, orientation: Orientation::Axis([189, 190, 191]) },
    Placeable { item_id: 185, default_state: 193, orientation: Orientation::Axis([192, 193, 194]) },
    Placeable { item_id: 186, default_state: 196, orientation: Orientation::Axis([195, 196, 197]) },
    Placeable { item_id: 187, default_state: 202, orientation: Orientation::Axis([201, 202, 203]) },
    Placeable { item_id: 188, default_state: 205, orientation: Orientation::Axis([204, 205, 206]) },
    Placeable { item_id: 189, default_state: 24323, orientation: Orientation::Axis([24322, 24323, 24324]) },
    Placeable { item_id: 190, default_state: 24306, orientation: Orientation::Axis([24305, 24306, 24307]) },
    Placeable { item_id: 191, default_state: 238, orientation: Orientation::Axis([237, 238, 239]) },
    Placeable { item_id: 192, default_state: 241, orientation: Orientation::Axis([240, 241, 242]) },
    Placeable { item_id: 193, default_state: 244, orientation: Orientation::Axis([243, 244, 245]) },
    Placeable { item_id: 194, default_state: 247, orientation: Orientation::Axis([246, 247, 248]) },
    Placeable { item_id: 195, default_state: 250, orientation: Orientation::Axis([249, 250, 251]) },
    Placeable { item_id: 196, default_state: 253, orientation: Orientation::Axis([252, 253, 254]) },
    Placeable { item_id: 197, default_state: 256, orientation: Orientation::Axis([255, 256, 257]) },
    Placeable { item_id: 198, default_state: 259, orientation: Orientation::Axis([258, 259, 260]) },
    Placeable { item_id: 199, default_state: 262, orientation: Orientation::Axis([261, 262, 263]) },
    Placeable { item_id: 200, default_state: 265, orientation: Orientation::Axis([264, 265, 266]) },
    Placeable { item_id: 201, default_state: 24329, orientation: Orientation::Axis([24328, 24329, 24330]) },
    Placeable { item_id: 202, default_state: 24312, orientation: Orientation::Axis([24311, 24312, 24313]) },
    Placeable { item_id: 203, default_state: 208, orientation: Orientation::Axis([207, 208, 209]) },
    Placeable { item_id: 204, default_state: 211, orientation: Orientation::Axis([210, 211, 212]) },
    Placeable { item_id: 205, default_state: 214, orientation: Orientation::Axis([213, 214, 215]) },
    Placeable { item_id: 206, default_state: 217, orientation: Orientation::Axis([216, 217, 218]) },
    Placeable { item_id: 207, default_state: 220, orientation: Orientation::Axis([219, 220, 221]) },
    Placeable { item_id: 208, default_state: 223, orientation: Orientation::Axis([222, 223, 224]) },
    Placeable { item_id: 209, default_state: 226, orientation: Orientation::Axis([225, 226, 227]) },
    Placeable { item_id: 210, default_state: 23, orientation: Orientation::Axis([22, 23, 24]) },
    Placeable { item_id: 211, default_state: 229, orientation: Orientation::Axis([228, 229, 230]) },
    Placeable { item_id: 212, default_state: 232, orientation: Orientation::Axis([231, 232, 233]) },
    Placeable { item_id: 213, default_state: 235, orientation: Orientation::Axis([234, 235, 236]) },
    Placeable { item_id: 214, default_state: 24326, orientation: Orientation::Axis([24325, 24326, 24327]) },
    Placeable { item_id: 215, default_state: 24309, orientation: Orientation::Axis([24308, 24309, 24310]) },
    Placeable { item_id: 267, default_state: 2436, orientation: Orientation::Stairs([2436, 2426, 2496, 2486, 2456, 2446, 2476, 2466]) },
    Placeable { item_id: 268, default_state: 2516, orientation: Orientation::Stairs([2516, 2506, 2576, 2566, 2536, 2526, 2556, 2546]) },
    Placeable { item_id: 269, default_state: 2596, orientation: Orientation::Stairs([2596, 2586, 2656, 2646, 2616, 2606, 2636, 2626]) },
    Placeable { item_id: 270, default_state: 2676, orientation: Orientation::Stairs([2676, 2666, 2736, 2726, 2696, 2686, 2716, 2706]) },
    Placeable { item_id: 271, default_state: 2756, orientation: Orientation::Stairs([2756, 2746, 2816, 2806, 2776, 2766, 2796, 2786]) },
    Placeable { item_id: 272, default_state: 2836, orientation: Orientation::Stairs([2836, 2826, 2896, 2886, 2856, 2846, 2876, 2866]) },
    Placeable { item_id: 273, default_state: 2916, orientation: Orientation::Stairs([2916, 2906, 2976, 2966, 2936, 2926, 2956, 2946]) },
    Placeable { item_id: 274, default_state: 2996, orientation: Orientation::Stairs([2996, 2986, 3056, 3046, 3016, 3006, 3036, 3026]) },
    Placeable { item_id: 275, default_state: 3076, orientation: Orientation::Stairs([3076, 3066, 3136, 3126, 3096, 3086, 3116, 3106]) },
    Placeable { item_id: 276, default_state: 3156, orientation: Orientation::Stairs([3156, 3146, 3216, 3206, 3176, 3166, 3196, 3186]) },
    Placeable { item_id: 277, default_state: 3236, orientation: Orientation::Stairs([3236, 3226, 3296, 3286, 3256, 3246, 3276, 3266]) },
    Placeable { item_id: 278, default_state: 3316, orientation: Orientation::Stairs([3316, 3306, 3376, 3366, 3336, 3326, 3356, 3346]) },
    Placeable { item_id: 279, default_state: 3396, orientation: Orientation::Stairs([3396, 3386, 3456, 3446, 3416, 3406, 3436, 3426]) },
    Placeable { item_id: 280, default_state: 3476, orientation: Orientation::Stairs([3476, 3466, 3536, 3526, 3496, 3486, 3516, 3506]) },
    Placeable { item_id: 281, default_state: 3556, orientation: Orientation::Stairs([3556, 3546, 3616, 3606, 3576, 3566, 3596, 3586]) },
    Placeable { item_id: 282, default_state: 3636, orientation: Orientation::Stairs([3636, 3626, 3696, 3686, 3656, 3646, 3676, 3666]) },
    Placeable { item_id: 283, default_state: 3708, orientation: Orientation::Slab { bottom: 3708, top: 3706 } },
    Placeable { item_id: 284, default_state: 3714, orientation: Orientation::Slab { bottom: 3714, top: 3712 } },
    Placeable { item_id: 285, default_state: 3720, orientation: Orientation::Slab { bottom: 3720, top: 3718 } },
    Placeable { item_id: 286, default_state: 3726, orientation: Orientation::Slab { bottom: 3726, top: 3724 } },
    Placeable { item_id: 287, default_state: 3732, orientation: Orientation::Slab { bottom: 3732, top: 3730 } },
    Placeable { item_id: 288, default_state: 3738, orientation: Orientation::Slab { bottom: 3738, top: 3736 } },
    Placeable { item_id: 289, default_state: 3744, orientation: Orientation::Slab { bottom: 3744, top: 3742 } },
    Placeable { item_id: 290, default_state: 3750, orientation: Orientation::Slab { bottom: 3750, top: 3748 } },
    Placeable { item_id: 291, default_state: 3756, orientation: Orientation::Slab { bottom: 3756, top: 3754 } },
    Placeable { item_id: 292, default_state: 3762, orientation: Orientation::Slab { bottom: 3762, top: 3760 } },
    Placeable { item_id: 293, default_state: 3768, orientation: Orientation::Slab { bottom: 3768, top: 3766 } },
    Placeable { item_id: 294, default_state: 3774, orientation: Orientation::Slab { bottom: 3774, top: 3772 } },
    Placeable { item_id: 295, default_state: 3780, orientation: Orientation::Slab { bottom: 3780, top: 3778 } },
    Placeable { item_id: 296, default_state: 3786, orientation: Orientation::Slab { bottom: 3786, top: 3784 } },
    Placeable { item_id: 297, default_state: 3792, orientation: Orientation::Slab { bottom: 3792, top: 3790 } },
    Placeable { item_id: 298, default_state: 3798, orientation: Orientation::Slab { bottom: 3798, top: 3796 } },
    Placeable { item_id: 320, default_state: 11227, orientation: Orientation::Facing([11227, 11230, 11228, 11229]) },
    Placeable { item_id: 330, default_state: 33664, orientation: Orientation::Facing([33664, 33676, 33668, 33672]) },
    Placeable { item_id: 331, default_state: 33680, orientation: Orientation::Facing([33680, 33692, 33684, 33688]) },
    Placeable { item_id: 332, default_state: 33696, orientation: Orientation::Facing([33696, 33708, 33700, 33704]) },
    Placeable { item_id: 339, default_state: 33714, orientation: Orientation::Facing([33714, 33738, 33722, 33730]) },
    Placeable { item_id: 340, default_state: 33756, orientation: Orientation::Facing([33756, 33768, 33760, 33764]) },
    Placeable { item_id: 342, default_state: 15180, orientation: Orientation::Slab { bottom: 15180, top: 15178 } },
    Placeable { item_id: 343, default_state: 15186, orientation: Orientation::Slab { bottom: 15186, top: 15184 } },
    Placeable { item_id: 344, default_state: 15192, orientation: Orientation::Slab { bottom: 15192, top: 15190 } },
    Placeable { item_id: 345, default_state: 15198, orientation: Orientation::Slab { bottom: 15198, top: 15196 } },
    Placeable { item_id: 346, default_state: 15204, orientation: Orientation::Slab { bottom: 15204, top: 15202 } },
    Placeable { item_id: 347, default_state: 15210, orientation: Orientation::Slab { bottom: 15210, top: 15208 } },
    Placeable { item_id: 348, default_state: 15216, orientation: Orientation::Slab { bottom: 15216, top: 15214 } },
    Placeable { item_id: 349, default_state: 15222, orientation: Orientation::Slab { bottom: 15222, top: 15220 } },
    Placeable { item_id: 350, default_state: 15228, orientation: Orientation::Slab { bottom: 15228, top: 15226 } },
    Placeable { item_id: 351, default_state: 15234, orientation: Orientation::Slab { bottom: 15234, top: 15232 } },
    Placeable { item_id: 352, default_state: 15240, orientation: Orientation::Slab { bottom: 15240, top: 15238 } },
    Placeable { item_id: 353, default_state: 15246, orientation: Orientation::Slab { bottom: 15246, top: 15244 } },
    Placeable { item_id: 354, default_state: 24394, orientation: Orientation::Slab { bottom: 24394, top: 24392 } },
    Placeable { item_id: 355, default_state: 24400, orientation: Orientation::Slab { bottom: 24400, top: 24398 } },
    Placeable { item_id: 356, default_state: 15252, orientation: Orientation::Slab { bottom: 15252, top: 15250 } },
    Placeable { item_id: 357, default_state: 15325, orientation: Orientation::Slab { bottom: 15325, top: 15323 } },
    Placeable { item_id: 358, default_state: 15258, orientation: Orientation::Slab { bottom: 15258, top: 15256 } },
    Placeable { item_id: 359, default_state: 15264, orientation: Orientation::Slab { bottom: 15264, top: 15262 } },
    Placeable { item_id: 360, default_state: 15270, orientation: Orientation::Slab { bottom: 15270, top: 15268 } },
    Placeable { item_id: 361, default_state: 15276, orientation: Orientation::Slab { bottom: 15276, top: 15274 } },
    Placeable { item_id: 362, default_state: 15282, orientation: Orientation::Slab { bottom: 15282, top: 15280 } },
    Placeable { item_id: 363, default_state: 15288, orientation: Orientation::Slab { bottom: 15288, top: 15286 } },
    Placeable { item_id: 364, default_state: 15294, orientation: Orientation::Slab { bottom: 15294, top: 15292 } },
    Placeable { item_id: 365, default_state: 15300, orientation: Orientation::Slab { bottom: 15300, top: 15298 } },
    Placeable { item_id: 366, default_state: 15306, orientation: Orientation::Slab { bottom: 15306, top: 15304 } },
    Placeable { item_id: 367, default_state: 15312, orientation: Orientation::Slab { bottom: 15312, top: 15310 } },
    Placeable { item_id: 368, default_state: 15318, orientation: Orientation::Slab { bottom: 15318, top: 15316 } },
    Placeable { item_id: 369, default_state: 16691, orientation: Orientation::Slab { bottom: 16691, top: 16689 } },
    Placeable { item_id: 370, default_state: 14724, orientation: Orientation::Slab { bottom: 14724, top: 14722 } },
    Placeable { item_id: 371, default_state: 14730, orientation: Orientation::Slab { bottom: 14730, top: 14728 } },
    Placeable { item_id: 372, default_state: 14736, orientation: Orientation::Slab { bottom: 14736, top: 14734 } },
    Placeable { item_id: 378, default_state: 4101, orientation: Orientation::Facing([4101, 4149, 4117, 4133]) },
    Placeable { item_id: 379, default_state: 4165, orientation: Orientation::Facing([4165, 4213, 4181, 4197]) },
    Placeable { item_id: 380, default_state: 4229, orientation: Orientation::Facing([4229, 4277, 4245, 4261]) },
    Placeable { item_id: 381, default_state: 4293, orientation: Orientation::Facing([4293, 4341, 4309, 4325]) },
    Placeable { item_id: 382, default_state: 4357, orientation: Orientation::Facing([4357, 4405, 4373, 4389]) },
    Placeable { item_id: 383, default_state: 4421, orientation: Orientation::Facing([4421, 4469, 4437, 4453]) },
    Placeable { item_id: 384, default_state: 4485, orientation: Orientation::Facing([4485, 4533, 4501, 4517]) },
    Placeable { item_id: 385, default_state: 4549, orientation: Orientation::Facing([4549, 4597, 4565, 4581]) },
    Placeable { item_id: 386, default_state: 4741, orientation: Orientation::Facing([4741, 4789, 4757, 4773]) },
    Placeable { item_id: 387, default_state: 4613, orientation: Orientation::Facing([4613, 4661, 4629, 4645]) },
    Placeable { item_id: 388, default_state: 4677, orientation: Orientation::Facing([4677, 4725, 4693, 4709]) },
    Placeable { item_id: 389, default_state: 4805, orientation: Orientation::Facing([4805, 4853, 4821, 4837]) },
    Placeable { item_id: 390, default_state: 4869, orientation: Orientation::Facing([4869, 4917, 4885, 4901]) },
    Placeable { item_id: 392, default_state: 3899, orientation: Orientation::Facing([3899, 4091, 3963, 4027]) },
    Placeable { item_id: 393, default_state: 35452, orientation: Orientation::Facing([35452, 35458, 35454, 35456]) },
    Placeable { item_id: 396, default_state: 4926, orientation: Orientation::Torch { floor: 4926, wall: [4927, 4930, 4928, 4929] } },
    Placeable { item_id: 401, default_state: 16695, orientation: Orientation::Axis([16694, 16695, 16696]) },
    Placeable { item_id: 402, default_state: 16708, orientation: Orientation::Stairs([16708, 16698, 16768, 16758, 16728, 16718, 16748, 16738]) },
    Placeable { item_id: 404, default_state: 5452, orientation: Orientation::Axis([5446, 5452, 5458]) },
    Placeable { item_id: 408, default_state: 6884, orientation: Orientation::Facing([6884, 6890, 6886, 6888]) },
    Placeable { item_id: 409, default_state: 7308, orientation: Orientation::Facing([7308, 7314, 7310, 7312]) },
    Placeable { item_id: 410, default_state: 7346, orientation: Orientation::Stairs([7346, 7336, 7406, 7396, 7366, 7356, 7386, 7376]) },
    Placeable { item_id: 432, default_state: 8689, orientation: Orientation::Facing([8689, 8692, 8690, 8691]) },
    Placeable { item_id: 433, default_state: 8693, orientation: Orientation::Facing([8693, 8696, 8694, 8695]) },
    Placeable { item_id: 437, default_state: 8671, orientation: Orientation::Axis([8670, 8671, 8672]) },
    Placeable { item_id: 438, default_state: 8674, orientation: Orientation::Axis([8673, 8674, 8675]) },
    Placeable { item_id: 449, default_state: 35424, orientation: Orientation::Axis([35423, 35424, 35425]) },
    Placeable { item_id: 474, default_state: 9983, orientation: Orientation::Axis([9981, 9983, 9985]) },
    Placeable { item_id: 475, default_state: 9989, orientation: Orientation::Axis([9987, 9989, 9991]) },
    Placeable { item_id: 476, default_state: 9995, orientation: Orientation::Axis([9993, 9995, 9997]) },
    Placeable { item_id: 477, default_state: 10001, orientation: Orientation::Axis([9999, 10001, 10003]) },
    Placeable { item_id: 478, default_state: 10007, orientation: Orientation::Axis([10005, 10007, 10009]) },
    Placeable { item_id: 479, default_state: 10013, orientation: Orientation::Axis([10011, 10013, 10015]) },
    Placeable { item_id: 480, default_state: 10019, orientation: Orientation::Axis([10017, 10019, 10021]) },
    Placeable { item_id: 481, default_state: 10025, orientation: Orientation::Axis([10023, 10025, 10027]) },
    Placeable { item_id: 482, default_state: 10031, orientation: Orientation::Axis([10029, 10031, 10033]) },
    Placeable { item_id: 490, default_state: 10668, orientation: Orientation::Stairs([10668, 10658, 10728, 10718, 10688, 10678, 10708, 10698]) },
    Placeable { item_id: 491, default_state: 10740, orientation: Orientation::Slab { bottom: 10740, top: 10738 } },
    Placeable { item_id: 494, default_state: 10423, orientation: Orientation::Stairs([10423, 10413, 10483, 10473, 10443, 10433, 10463, 10453]) },
    Placeable { item_id: 495, default_state: 10503, orientation: Orientation::Stairs([10503, 10493, 10563, 10553, 10523, 10513, 10543, 10533]) },
    Placeable { item_id: 496, default_state: 10583, orientation: Orientation::Stairs([10583, 10573, 10643, 10633, 10603, 10593, 10623, 10613]) },
    Placeable { item_id: 503, default_state: 11112, orientation: Orientation::Stairs([11112, 11102, 11172, 11162, 11132, 11122, 11152, 11142]) },
    Placeable { item_id: 509, default_state: 11207, orientation: Orientation::Facing([11207, 11210, 11208, 11209]) },
    Placeable { item_id: 513, default_state: 11246, orientation: Orientation::Stairs([11246, 11236, 11306, 11296, 11266, 11256, 11286, 11276]) },
    Placeable { item_id: 514, default_state: 11318, orientation: Orientation::Facing([11318, 11324, 11320, 11322]) },
    Placeable { item_id: 516, default_state: 5474, orientation: Orientation::Stairs([5474, 5464, 5534, 5524, 5494, 5484, 5514, 5504]) },
    Placeable { item_id: 517, default_state: 11481, orientation: Orientation::Stairs([11481, 11471, 11541, 11531, 11501, 11491, 11521, 11511]) },
    Placeable { item_id: 518, default_state: 11561, orientation: Orientation::Stairs([11561, 11551, 11621, 11611, 11581, 11571, 11601, 11591]) },
    Placeable { item_id: 519, default_state: 11641, orientation: Orientation::Stairs([11641, 11631, 11701, 11691, 11661, 11651, 11681, 11671]) },
    Placeable { item_id: 520, default_state: 13750, orientation: Orientation::Stairs([13750, 13740, 13810, 13800, 13770, 13760, 13790, 13780]) },
    Placeable { item_id: 521, default_state: 13830, orientation: Orientation::Stairs([13830, 13820, 13890, 13880, 13850, 13840, 13870, 13860]) },
    Placeable { item_id: 522, default_state: 13910, orientation: Orientation::Stairs([13910, 13900, 13970, 13960, 13930, 13920, 13950, 13940]) },
    Placeable { item_id: 523, default_state: 13990, orientation: Orientation::Stairs([13990, 13980, 14050, 14040, 14010, 14000, 14030, 14020]) },
    Placeable { item_id: 524, default_state: 14070, orientation: Orientation::Stairs([14070, 14060, 14130, 14120, 14090, 14080, 14110, 14100]) },
    Placeable { item_id: 525, default_state: 14150, orientation: Orientation::Stairs([14150, 14140, 14210, 14200, 14170, 14160, 14190, 14180]) },
    Placeable { item_id: 526, default_state: 14230, orientation: Orientation::Stairs([14230, 14220, 14290, 14280, 14250, 14240, 14270, 14260]) },
    Placeable { item_id: 527, default_state: 14310, orientation: Orientation::Stairs([14310, 14300, 14370, 14360, 14330, 14320, 14350, 14340]) },
    Placeable { item_id: 528, default_state: 24674, orientation: Orientation::Stairs([24674, 24664, 24734, 24724, 24694, 24684, 24714, 24704]) },
    Placeable { item_id: 529, default_state: 24754, orientation: Orientation::Stairs([24754, 24744, 24814, 24804, 24774, 24764, 24794, 24784]) },
    Placeable { item_id: 554, default_state: 12962, orientation: Orientation::Facing([12962, 12965, 12963, 12964]) },
    Placeable { item_id: 555, default_state: 12966, orientation: Orientation::Facing([12966, 12969, 12967, 12968]) },
    Placeable { item_id: 556, default_state: 12970, orientation: Orientation::Facing([12970, 12973, 12971, 12972]) },
    Placeable { item_id: 560, default_state: 13093, orientation: Orientation::Axis([13092, 13093, 13094]) },
    Placeable { item_id: 561, default_state: 13106, orientation: Orientation::Stairs([13106, 13096, 13166, 13156, 13126, 13116, 13146, 13136]) },
    Placeable { item_id: 580, default_state: 14741, orientation: Orientation::Axis([14740, 14741, 14742]) },
    Placeable { item_id: 641, default_state: 14492, orientation: Orientation::Stairs([14492, 14482, 14552, 14542, 14512, 14502, 14532, 14522]) },
    Placeable { item_id: 642, default_state: 14572, orientation: Orientation::Stairs([14572, 14562, 14632, 14622, 14592, 14582, 14612, 14602]) },
    Placeable { item_id: 643, default_state: 14652, orientation: Orientation::Stairs([14652, 14642, 14712, 14702, 14672, 14662, 14692, 14682]) },
    Placeable { item_id: 648, default_state: 15108, orientation: Orientation::Stairs([15108, 15098, 15168, 15158, 15128, 15118, 15148, 15138]) },
    Placeable { item_id: 655, default_state: 16830, orientation: Orientation::Axis([16829, 16830, 16831]) },
    Placeable { item_id: 674, default_state: 16947, orientation: Orientation::Facing([16947, 16950, 16948, 16949]) },
    Placeable { item_id: 675, default_state: 16951, orientation: Orientation::Facing([16951, 16954, 16952, 16953]) },
    Placeable { item_id: 676, default_state: 16955, orientation: Orientation::Facing([16955, 16958, 16956, 16957]) },
    Placeable { item_id: 677, default_state: 16959, orientation: Orientation::Facing([16959, 16962, 16960, 16961]) },
    Placeable { item_id: 678, default_state: 16963, orientation: Orientation::Facing([16963, 16966, 16964, 16965]) },
    Placeable { item_id: 679, default_state: 16967, orientation: Orientation::Facing([16967, 16970, 16968, 16969]) },
    Placeable { item_id: 680, default_state: 16971, orientation: Orientation::Facing([16971, 16974, 16972, 16973]) },
    Placeable { item_id: 681, default_state: 16975, orientation: Orientation::Facing([16975, 16978, 16976, 16977]) },
    Placeable { item_id: 682, default_state: 16979, orientation: Orientation::Facing([16979, 16982, 16980, 16981]) },
    Placeable { item_id: 683, default_state: 16983, orientation: Orientation::Facing([16983, 16986, 16984, 16985]) },
    Placeable { item_id: 684, default_state: 16987, orientation: Orientation::Facing([16987, 16990, 16988, 16989]) },
    Placeable { item_id: 685, default_state: 16991, orientation: Orientation::Facing([16991, 16994, 16992, 16993]) },
    Placeable { item_id: 686, default_state: 16995, orientation: Orientation::Facing([16995, 16998, 16996, 16997]) },
    Placeable { item_id: 687, default_state: 16999, orientation: Orientation::Facing([16999, 17002, 17000, 17001]) },
    Placeable { item_id: 688, default_state: 17003, orientation: Orientation::Facing([17003, 17006, 17004, 17005]) },
    Placeable { item_id: 689, default_state: 17007, orientation: Orientation::Facing([17007, 17010, 17008, 17009]) },
    Placeable { item_id: 706, default_state: 17038, orientation: Orientation::Stairs([17038, 17028, 17098, 17088, 17058, 17048, 17078, 17068]) },
    Placeable { item_id: 707, default_state: 17118, orientation: Orientation::Stairs([17118, 17108, 17178, 17168, 17138, 17128, 17158, 17148]) },
    Placeable { item_id: 708, default_state: 17198, orientation: Orientation::Stairs([17198, 17188, 17258, 17248, 17218, 17208, 17238, 17228]) },
    Placeable { item_id: 709, default_state: 17278, orientation: Orientation::Stairs([17278, 17268, 17338, 17328, 17298, 17288, 17318, 17308]) },
    Placeable { item_id: 710, default_state: 17358, orientation: Orientation::Stairs([17358, 17348, 17418, 17408, 17378, 17368, 17398, 17388]) },
    Placeable { item_id: 711, default_state: 17438, orientation: Orientation::Stairs([17438, 17428, 17498, 17488, 17458, 17448, 17478, 17468]) },
    Placeable { item_id: 712, default_state: 17518, orientation: Orientation::Stairs([17518, 17508, 17578, 17568, 17538, 17528, 17558, 17548]) },
    Placeable { item_id: 713, default_state: 17598, orientation: Orientation::Stairs([17598, 17588, 17658, 17648, 17618, 17608, 17638, 17628]) },
    Placeable { item_id: 714, default_state: 17678, orientation: Orientation::Stairs([17678, 17668, 17738, 17728, 17698, 17688, 17718, 17708]) },
    Placeable { item_id: 715, default_state: 17758, orientation: Orientation::Stairs([17758, 17748, 17818, 17808, 17778, 17768, 17798, 17788]) },
    Placeable { item_id: 716, default_state: 17838, orientation: Orientation::Stairs([17838, 17828, 17898, 17888, 17858, 17848, 17878, 17868]) },
    Placeable { item_id: 717, default_state: 17918, orientation: Orientation::Stairs([17918, 17908, 17978, 17968, 17938, 17928, 17958, 17948]) },
    Placeable { item_id: 718, default_state: 17998, orientation: Orientation::Stairs([17998, 17988, 18058, 18048, 18018, 18008, 18038, 18028]) },
    Placeable { item_id: 719, default_state: 18078, orientation: Orientation::Stairs([18078, 18068, 18138, 18128, 18098, 18088, 18118, 18108]) },
    Placeable { item_id: 720, default_state: 18158, orientation: Orientation::Stairs([18158, 18148, 18218, 18208, 18178, 18168, 18198, 18188]) },
    Placeable { item_id: 721, default_state: 18238, orientation: Orientation::Stairs([18238, 18228, 18298, 18288, 18258, 18248, 18278, 18268]) },
    Placeable { item_id: 722, default_state: 18310, orientation: Orientation::Slab { bottom: 18310, top: 18308 } },
    Placeable { item_id: 723, default_state: 18316, orientation: Orientation::Slab { bottom: 18316, top: 18314 } },
    Placeable { item_id: 724, default_state: 18322, orientation: Orientation::Slab { bottom: 18322, top: 18320 } },
    Placeable { item_id: 725, default_state: 18328, orientation: Orientation::Slab { bottom: 18328, top: 18326 } },
    Placeable { item_id: 726, default_state: 18334, orientation: Orientation::Slab { bottom: 18334, top: 18332 } },
    Placeable { item_id: 727, default_state: 18340, orientation: Orientation::Slab { bottom: 18340, top: 18338 } },
    Placeable { item_id: 728, default_state: 18346, orientation: Orientation::Slab { bottom: 18346, top: 18344 } },
    Placeable { item_id: 729, default_state: 18352, orientation: Orientation::Slab { bottom: 18352, top: 18350 } },
    Placeable { item_id: 730, default_state: 18358, orientation: Orientation::Slab { bottom: 18358, top: 18356 } },
    Placeable { item_id: 731, default_state: 18364, orientation: Orientation::Slab { bottom: 18364, top: 18362 } },
    Placeable { item_id: 732, default_state: 18370, orientation: Orientation::Slab { bottom: 18370, top: 18368 } },
    Placeable { item_id: 733, default_state: 18376, orientation: Orientation::Slab { bottom: 18376, top: 18374 } },
    Placeable { item_id: 734, default_state: 18382, orientation: Orientation::Slab { bottom: 18382, top: 18380 } },
    Placeable { item_id: 735, default_state: 18388, orientation: Orientation::Slab { bottom: 18388, top: 18386 } },
    Placeable { item_id: 736, default_state: 18394, orientation: Orientation::Slab { bottom: 18394, top: 18392 } },
    Placeable { item_id: 737, default_state: 18400, orientation: Orientation::Slab { bottom: 18400, top: 18398 } },
    Placeable { item_id: 756, default_state: 18463, orientation: Orientation::Facing([18463, 18487, 18471, 18479]) },
    Placeable { item_id: 789, default_state: 18664, orientation: Orientation::Stairs([18664, 18654, 18724, 18714, 18684, 18674, 18704, 18694]) },
    Placeable { item_id: 790, default_state: 18744, orientation: Orientation::Stairs([18744, 18734, 18804, 18794, 18764, 18754, 18784, 18774]) },
    Placeable { item_id: 791, default_state: 18824, orientation: Orientation::Stairs([18824, 18814, 18884, 18874, 18844, 18834, 18864, 18854]) },
    Placeable { item_id: 792, default_state: 18904, orientation: Orientation::Stairs([18904, 18894, 18964, 18954, 18924, 18914, 18944, 18934]) },
    Placeable { item_id: 793, default_state: 18984, orientation: Orientation::Stairs([18984, 18974, 19044, 19034, 19004, 18994, 19024, 19014]) },
    Placeable { item_id: 794, default_state: 19064, orientation: Orientation::Stairs([19064, 19054, 19124, 19114, 19084, 19074, 19104, 19094]) },
    Placeable { item_id: 795, default_state: 19144, orientation: Orientation::Stairs([19144, 19134, 19204, 19194, 19164, 19154, 19184, 19174]) },
    Placeable { item_id: 796, default_state: 19224, orientation: Orientation::Stairs([19224, 19214, 19284, 19274, 19244, 19234, 19264, 19254]) },
    Placeable { item_id: 797, default_state: 19304, orientation: Orientation::Stairs([19304, 19294, 19364, 19354, 19324, 19314, 19344, 19334]) },
    Placeable { item_id: 798, default_state: 19384, orientation: Orientation::Stairs([19384, 19374, 19444, 19434, 19404, 19394, 19424, 19414]) },
    Placeable { item_id: 799, default_state: 19464, orientation: Orientation::Stairs([19464, 19454, 19524, 19514, 19484, 19474, 19504, 19494]) },
    Placeable { item_id: 800, default_state: 19544, orientation: Orientation::Stairs([19544, 19534, 19604, 19594, 19564, 19554, 19584, 19574]) },
    Placeable { item_id: 801, default_state: 19624, orientation: Orientation::Stairs([19624, 19614, 19684, 19674, 19644, 19634, 19664, 19654]) },
    Placeable { item_id: 802, default_state: 19704, orientation: Orientation::Stairs([19704, 19694, 19764, 19754, 19724, 19714, 19744, 19734]) },
    Placeable { item_id: 803, default_state: 33788, orientation: Orientation::Stairs([33788, 33778, 33848, 33838, 33808, 33798, 33828, 33818]) },
    Placeable { item_id: 804, default_state: 34199, orientation: Orientation::Stairs([34199, 34189, 34259, 34249, 34219, 34209, 34239, 34229]) },
    Placeable { item_id: 805, default_state: 35021, orientation: Orientation::Stairs([35021, 35011, 35081, 35071, 35041, 35031, 35061, 35051]) },
    Placeable { item_id: 806, default_state: 34610, orientation: Orientation::Stairs([34610, 34600, 34670, 34660, 34630, 34620, 34650, 34640]) },
    Placeable { item_id: 807, default_state: 19776, orientation: Orientation::Slab { bottom: 19776, top: 19774 } },
    Placeable { item_id: 808, default_state: 19782, orientation: Orientation::Slab { bottom: 19782, top: 19780 } },
    Placeable { item_id: 809, default_state: 19788, orientation: Orientation::Slab { bottom: 19788, top: 19786 } },
    Placeable { item_id: 810, default_state: 19794, orientation: Orientation::Slab { bottom: 19794, top: 19792 } },
    Placeable { item_id: 811, default_state: 19800, orientation: Orientation::Slab { bottom: 19800, top: 19798 } },
    Placeable { item_id: 812, default_state: 19806, orientation: Orientation::Slab { bottom: 19806, top: 19804 } },
    Placeable { item_id: 813, default_state: 19812, orientation: Orientation::Slab { bottom: 19812, top: 19810 } },
    Placeable { item_id: 814, default_state: 19818, orientation: Orientation::Slab { bottom: 19818, top: 19816 } },
    Placeable { item_id: 815, default_state: 19824, orientation: Orientation::Slab { bottom: 19824, top: 19822 } },
    Placeable { item_id: 816, default_state: 19830, orientation: Orientation::Slab { bottom: 19830, top: 19828 } },
    Placeable { item_id: 817, default_state: 19836, orientation: Orientation::Slab { bottom: 19836, top: 19834 } },
    Placeable { item_id: 818, default_state: 19842, orientation: Orientation::Slab { bottom: 19842, top: 19840 } },
    Placeable { item_id: 819, default_state: 19848, orientation: Orientation::Slab { bottom: 19848, top: 19846 } },
    Placeable { item_id: 820, default_state: 33860, orientation: Orientation::Slab { bottom: 33860, top: 33858 } },
    Placeable { item_id: 821, default_state: 34271, orientation: Orientation::Slab { bottom: 34271, top: 34269 } },
    Placeable { item_id: 822, default_state: 35093, orientation: Orientation::Slab { bottom: 35093, top: 35091 } },
    Placeable { item_id: 823, default_state: 34682, orientation: Orientation::Slab { bottom: 34682, top: 34680 } },
    Placeable { item_id: 828, default_state: 8707, orientation: Orientation::Facing([8707, 8719, 8711, 8715]) },
    Placeable { item_id: 829, default_state: 13031, orientation: Orientation::Facing([13031, 13043, 13035, 13039]) },
    Placeable { item_id: 838, default_state: 24144, orientation: Orientation::Facing([24144, 24156, 24148, 24152]) },
    Placeable { item_id: 840, default_state: 8448, orientation: Orientation::Facing([8448, 8454, 8450, 8452]) },
    Placeable { item_id: 851, default_state: 30617, orientation: Orientation::Facing([30617, 30905, 30713, 30809]) },
    Placeable { item_id: 852, default_state: 11334, orientation: Orientation::Facing([11334, 11340, 11336, 11338]) },
    Placeable { item_id: 857, default_state: 8574, orientation: Orientation::Facing([8574, 8580, 8576, 8578]) },
    Placeable { item_id: 858, default_state: 26111, orientation: Orientation::Facing([26111, 26117, 26113, 26115]) },
    Placeable { item_id: 859, default_state: 12427, orientation: Orientation::Facing([12427, 12433, 12429, 12431]) },
    Placeable { item_id: 860, default_state: 12451, orientation: Orientation::Facing([12451, 12457, 12453, 12455]) },
    Placeable { item_id: 861, default_state: 12475, orientation: Orientation::Facing([12475, 12481, 12477, 12479]) },
    Placeable { item_id: 862, default_state: 12499, orientation: Orientation::Facing([12499, 12505, 12501, 12503]) },
    Placeable { item_id: 863, default_state: 12523, orientation: Orientation::Facing([12523, 12529, 12525, 12527]) },
    Placeable { item_id: 864, default_state: 12547, orientation: Orientation::Facing([12547, 12553, 12549, 12551]) },
    Placeable { item_id: 865, default_state: 12571, orientation: Orientation::Facing([12571, 12577, 12573, 12575]) },
    Placeable { item_id: 866, default_state: 12595, orientation: Orientation::Facing([12595, 12601, 12597, 12599]) },
    Placeable { item_id: 867, default_state: 12619, orientation: Orientation::Facing([12619, 12625, 12621, 12623]) },
    Placeable { item_id: 868, default_state: 12643, orientation: Orientation::Facing([12643, 12649, 12645, 12647]) },
    Placeable { item_id: 869, default_state: 12667, orientation: Orientation::Facing([12667, 12673, 12669, 12671]) },
    Placeable { item_id: 870, default_state: 24832, orientation: Orientation::Facing([24832, 24838, 24834, 24836]) },
    Placeable { item_id: 871, default_state: 24856, orientation: Orientation::Facing([24856, 24862, 24858, 24860]) },
    Placeable { item_id: 889, default_state: 8476, orientation: Orientation::Facing([8476, 8524, 8492, 8508]) },
    Placeable { item_id: 890, default_state: 7254, orientation: Orientation::Facing([7254, 7302, 7270, 7286]) },
    Placeable { item_id: 891, default_state: 15982, orientation: Orientation::Facing([15982, 16030, 15998, 16014]) },
    Placeable { item_id: 892, default_state: 16046, orientation: Orientation::Facing([16046, 16094, 16062, 16078]) },
    Placeable { item_id: 893, default_state: 16110, orientation: Orientation::Facing([16110, 16158, 16126, 16142]) },
    Placeable { item_id: 894, default_state: 16174, orientation: Orientation::Facing([16174, 16222, 16190, 16206]) },
    Placeable { item_id: 895, default_state: 16238, orientation: Orientation::Facing([16238, 16286, 16254, 16270]) },
    Placeable { item_id: 896, default_state: 16302, orientation: Orientation::Facing([16302, 16350, 16318, 16334]) },
    Placeable { item_id: 897, default_state: 16366, orientation: Orientation::Facing([16366, 16414, 16382, 16398]) },
    Placeable { item_id: 898, default_state: 16430, orientation: Orientation::Facing([16430, 16478, 16446, 16462]) },
    Placeable { item_id: 899, default_state: 16494, orientation: Orientation::Facing([16494, 16542, 16510, 16526]) },
    Placeable { item_id: 900, default_state: 16558, orientation: Orientation::Facing([16558, 16606, 16574, 16590]) },
    Placeable { item_id: 901, default_state: 24882, orientation: Orientation::Facing([24882, 24930, 24898, 24914]) },
    Placeable { item_id: 902, default_state: 24946, orientation: Orientation::Facing([24946, 24994, 24962, 24978]) },
    Placeable { item_id: 903, default_state: 31864, orientation: Orientation::Facing([31864, 31912, 31880, 31896]) },
    Placeable { item_id: 904, default_state: 31928, orientation: Orientation::Facing([31928, 31976, 31944, 31960]) },
    Placeable { item_id: 905, default_state: 31992, orientation: Orientation::Facing([31992, 32040, 32008, 32024]) },
    Placeable { item_id: 906, default_state: 32056, orientation: Orientation::Facing([32056, 32104, 32072, 32088]) },
    Placeable { item_id: 907, default_state: 32120, orientation: Orientation::Facing([32120, 32168, 32136, 32152]) },
    Placeable { item_id: 908, default_state: 32184, orientation: Orientation::Facing([32184, 32232, 32200, 32216]) },
    Placeable { item_id: 909, default_state: 32248, orientation: Orientation::Facing([32248, 32296, 32264, 32280]) },
    Placeable { item_id: 910, default_state: 32312, orientation: Orientation::Facing([32312, 32360, 32328, 32344]) },
    Placeable { item_id: 911, default_state: 14429, orientation: Orientation::Facing([14429, 14477, 14445, 14461]) },
    Placeable { item_id: 912, default_state: 8799, orientation: Orientation::Facing([8799, 8847, 8815, 8831]) },
    Placeable { item_id: 913, default_state: 8863, orientation: Orientation::Facing([8863, 8911, 8879, 8895]) },
    Placeable { item_id: 914, default_state: 8927, orientation: Orientation::Facing([8927, 8975, 8943, 8959]) },
    Placeable { item_id: 915, default_state: 8991, orientation: Orientation::Facing([8991, 9039, 9007, 9023]) },
    Placeable { item_id: 916, default_state: 9055, orientation: Orientation::Facing([9055, 9103, 9071, 9087]) },
    Placeable { item_id: 917, default_state: 9119, orientation: Orientation::Facing([9119, 9167, 9135, 9151]) },
    Placeable { item_id: 918, default_state: 9183, orientation: Orientation::Facing([9183, 9231, 9199, 9215]) },
    Placeable { item_id: 919, default_state: 9247, orientation: Orientation::Facing([9247, 9295, 9263, 9279]) },
    Placeable { item_id: 920, default_state: 9311, orientation: Orientation::Facing([9311, 9359, 9327, 9343]) },
    Placeable { item_id: 921, default_state: 9375, orientation: Orientation::Facing([9375, 9423, 9391, 9407]) },
    Placeable { item_id: 922, default_state: 9439, orientation: Orientation::Facing([9439, 9487, 9455, 9471]) },
    Placeable { item_id: 923, default_state: 24486, orientation: Orientation::Facing([24486, 24534, 24502, 24518]) },
    Placeable { item_id: 924, default_state: 24550, orientation: Orientation::Facing([24550, 24598, 24566, 24582]) },
    Placeable { item_id: 925, default_state: 32380, orientation: Orientation::Facing([32380, 32428, 32396, 32412]) },
    Placeable { item_id: 926, default_state: 32444, orientation: Orientation::Facing([32444, 32492, 32460, 32476]) },
    Placeable { item_id: 927, default_state: 32508, orientation: Orientation::Facing([32508, 32556, 32524, 32540]) },
    Placeable { item_id: 928, default_state: 32572, orientation: Orientation::Facing([32572, 32620, 32588, 32604]) },
    Placeable { item_id: 929, default_state: 32636, orientation: Orientation::Facing([32636, 32684, 32652, 32668]) },
    Placeable { item_id: 930, default_state: 32700, orientation: Orientation::Facing([32700, 32748, 32716, 32732]) },
    Placeable { item_id: 931, default_state: 32764, orientation: Orientation::Facing([32764, 32812, 32780, 32796]) },
    Placeable { item_id: 932, default_state: 32828, orientation: Orientation::Facing([32828, 32876, 32844, 32860]) },
    Placeable { item_id: 933, default_state: 10387, orientation: Orientation::Facing([10387, 10411, 10395, 10403]) },
    Placeable { item_id: 934, default_state: 15338, orientation: Orientation::Facing([15338, 15362, 15346, 15354]) },
    Placeable { item_id: 935, default_state: 15370, orientation: Orientation::Facing([15370, 15394, 15378, 15386]) },
    Placeable { item_id: 936, default_state: 15402, orientation: Orientation::Facing([15402, 15426, 15410, 15418]) },
    Placeable { item_id: 937, default_state: 15434, orientation: Orientation::Facing([15434, 15458, 15442, 15450]) },
    Placeable { item_id: 938, default_state: 15466, orientation: Orientation::Facing([15466, 15490, 15474, 15482]) },
    Placeable { item_id: 939, default_state: 15498, orientation: Orientation::Facing([15498, 15522, 15506, 15514]) },
    Placeable { item_id: 940, default_state: 15530, orientation: Orientation::Facing([15530, 15554, 15538, 15546]) },
    Placeable { item_id: 941, default_state: 15562, orientation: Orientation::Facing([15562, 15586, 15570, 15578]) },
    Placeable { item_id: 942, default_state: 15594, orientation: Orientation::Facing([15594, 15618, 15602, 15610]) },
    Placeable { item_id: 943, default_state: 15626, orientation: Orientation::Facing([15626, 15650, 15634, 15642]) },
    Placeable { item_id: 944, default_state: 24606, orientation: Orientation::Facing([24606, 24630, 24614, 24622]) },
    Placeable { item_id: 945, default_state: 24638, orientation: Orientation::Facing([24638, 24662, 24646, 24654]) },
    Placeable { item_id: 1199, default_state: 11215, orientation: Orientation::Facing([11215, 11218, 11216, 11217]) },
    Placeable { item_id: 1220, default_state: 2033, orientation: Orientation::Facing([2033, 2045, 2037, 2041]) },
    Placeable { item_id: 1221, default_state: 2049, orientation: Orientation::Facing([2049, 2061, 2053, 2057]) },
    Placeable { item_id: 1222, default_state: 2065, orientation: Orientation::Facing([2065, 2077, 2069, 2073]) },
    Placeable { item_id: 1223, default_state: 2081, orientation: Orientation::Facing([2081, 2093, 2085, 2089]) },
    Placeable { item_id: 1224, default_state: 2097, orientation: Orientation::Facing([2097, 2109, 2101, 2105]) },
    Placeable { item_id: 1225, default_state: 2113, orientation: Orientation::Facing([2113, 2125, 2117, 2121]) },
    Placeable { item_id: 1226, default_state: 2129, orientation: Orientation::Facing([2129, 2141, 2133, 2137]) },
    Placeable { item_id: 1227, default_state: 2145, orientation: Orientation::Facing([2145, 2157, 2149, 2153]) },
    Placeable { item_id: 1228, default_state: 2161, orientation: Orientation::Facing([2161, 2173, 2165, 2169]) },
    Placeable { item_id: 1229, default_state: 2177, orientation: Orientation::Facing([2177, 2189, 2181, 2185]) },
    Placeable { item_id: 1230, default_state: 2193, orientation: Orientation::Facing([2193, 2205, 2197, 2201]) },
    Placeable { item_id: 1231, default_state: 2209, orientation: Orientation::Facing([2209, 2221, 2213, 2217]) },
    Placeable { item_id: 1232, default_state: 2225, orientation: Orientation::Facing([2225, 2237, 2229, 2233]) },
    Placeable { item_id: 1233, default_state: 2241, orientation: Orientation::Facing([2241, 2253, 2245, 2249]) },
    Placeable { item_id: 1234, default_state: 2257, orientation: Orientation::Facing([2257, 2269, 2261, 2265]) },
    Placeable { item_id: 1235, default_state: 2273, orientation: Orientation::Facing([2273, 2285, 2277, 2281]) },
    Placeable { item_id: 1236, default_state: 2289, orientation: Orientation::Facing([2289, 2301, 2293, 2297]) },
    Placeable { item_id: 1494, default_state: 24095, orientation: Orientation::Facing([24095, 24098, 24096, 24097]) },
    Placeable { item_id: 1508, default_state: 24112, orientation: Orientation::Facing([24112, 24118, 24114, 24116]) },
    Placeable { item_id: 1509, default_state: 24120, orientation: Orientation::Facing([24120, 24126, 24122, 24124]) },
    Placeable { item_id: 1512, default_state: 24133, orientation: Orientation::Facing([24133, 24136, 24134, 24135]) },
    Placeable { item_id: 1514, default_state: 24158, orientation: Orientation::Facing([24158, 24161, 24159, 24160]) },
    Placeable { item_id: 1515, default_state: 24163, orientation: Orientation::Facing([24163, 24169, 24165, 24167]) },
    Placeable { item_id: 1528, default_state: 24237, orientation: Orientation::Facing([24237, 24261, 24245, 24253]) },
    Placeable { item_id: 1529, default_state: 24269, orientation: Orientation::Facing([24269, 24293, 24277, 24285]) },
    Placeable { item_id: 1532, default_state: 25125, orientation: Orientation::Facing([25125, 25143, 25131, 25137]) },
    Placeable { item_id: 1533, default_state: 25149, orientation: Orientation::Facing([25149, 25167, 25155, 25161]) },
    Placeable { item_id: 1539, default_state: 25596, orientation: Orientation::Slab { bottom: 25596, top: 25594 } },
    Placeable { item_id: 1540, default_state: 25200, orientation: Orientation::Stairs([25200, 25190, 25260, 25250, 25220, 25210, 25240, 25230]) },
    Placeable { item_id: 1543, default_state: 26097, orientation: Orientation::Slab { bottom: 26097, top: 26095 } },
    Placeable { item_id: 1544, default_state: 26025, orientation: Orientation::Stairs([26025, 26015, 26085, 26075, 26045, 26035, 26065, 26055]) },
    Placeable { item_id: 1547, default_state: 25606, orientation: Orientation::Slab { bottom: 25606, top: 25604 } },
    Placeable { item_id: 1548, default_state: 25620, orientation: Orientation::Stairs([25620, 25610, 25680, 25670, 25640, 25630, 25660, 25650]) },
    Placeable { item_id: 1574, default_state: 35433, orientation: Orientation::Axis([35432, 35433, 35434]) },
    Placeable { item_id: 1575, default_state: 35436, orientation: Orientation::Axis([35435, 35436, 35437]) },
    Placeable { item_id: 1576, default_state: 35439, orientation: Orientation::Axis([35438, 35439, 35440]) },
    Placeable { item_id: 1646, default_state: 33118, orientation: Orientation::Facing([33118, 33124, 33120, 33122]) },
    Placeable { item_id: 1647, default_state: 33150, orientation: Orientation::Facing([33150, 33156, 33152, 33154]) },
    Placeable { item_id: 1648, default_state: 33182, orientation: Orientation::Facing([33182, 33188, 33184, 33186]) },
    Placeable { item_id: 1649, default_state: 33214, orientation: Orientation::Facing([33214, 33220, 33216, 33218]) },
    Placeable { item_id: 1650, default_state: 33246, orientation: Orientation::Facing([33246, 33252, 33248, 33250]) },
    Placeable { item_id: 1651, default_state: 33278, orientation: Orientation::Facing([33278, 33284, 33280, 33282]) },
    Placeable { item_id: 1652, default_state: 33310, orientation: Orientation::Facing([33310, 33316, 33312, 33314]) },
    Placeable { item_id: 1653, default_state: 33342, orientation: Orientation::Facing([33342, 33348, 33344, 33346]) },
    Placeable { item_id: 1657, default_state: 35523, orientation: Orientation::Facing([35523, 35547, 35531, 35539]) },
];

/// Orientación de un objeto, si la cara cambia su estado.
pub fn placeable(item_id: i32) -> Option<&'static Placeable> {
    PLACEABLES
        .binary_search_by_key(&item_id, |entry| entry.item_id)
        .ok()
        .map(|index| &PLACEABLES[index])
}

impl Placeable {
    /// Estado a colocar según la cara pulsada (`face`: 0 abajo, 1 arriba, 2 norte,
    /// 3 sur, 4 oeste, 5 este), la altura del clic dentro del bloque (`hit_y`,
    /// 0..1) y el giro del jugador (`yaw`, en grados).
    pub fn state_for(&self, face: i32, hit_y: f32, yaw: f32) -> i32 {
        match &self.orientation {
            Orientation::Axis(states) => states[axis_index(face)],
            Orientation::Stairs(states) => {
                let facing = player_facing(yaw);
                let half = half_index(face, hit_y);
                states[(facing * 2 + half) as usize]
            }
            Orientation::Slab { bottom, top } => {
                if half_index(face, hit_y) == 1 {
                    *top
                } else {
                    *bottom
                }
            }
            Orientation::Facing(states) => {
                states[((player_facing(yaw) + 2) % 4) as usize]
            }
            Orientation::Torch { floor, wall } => match face_facing(face) {
                Some(index) => wall[index as usize],
                None => *floor,
            },
        }
    }
}

/// Índice del eje de la cara: 0 x, 1 y, 2 z.
fn axis_index(face: i32) -> usize {
    match face {
        0 | 1 => 1,
        2 | 3 => 2,
        _ => 0,
    }
}

/// Índice de `half`: 0 abajo, 1 arriba. Como vanilla, arriba solo si se pulsa la
/// cara de abajo o si se pulsa un lado por encima de la mitad del bloque.
fn half_index(face: i32, hit_y: f32) -> i32 {
    if face != 0 && (face == 1 || hit_y <= 0.5) {
        0
    } else {
        1
    }
}

/// Dirección horizontal del jugador (0 norte, 1 este, 2 sur, 3 oeste) desde el giro.
fn player_facing(yaw: f32) -> i32 {
    let index = ((yaw / 90.0 + 0.5).floor() as i32) & 3;
    match index {
        0 => 2,
        1 => 3,
        2 => 0,
        _ => 1,
    }
}

/// Cara horizontal (0 norte, 1 este, 2 sur, 3 oeste), o `None` si es arriba o abajo.
fn face_facing(face: i32) -> Option<i32> {
    match face {
        2 => Some(0),
        5 => Some(1),
        3 => Some(2),
        4 => Some(3),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logs_take_the_axis_of_the_clicked_face() {
        let log = placeable(164).unwrap(); // oak_log
        assert_eq!(log.state_for(1, 0.5, 0.0), 140); // arriba -> y
        assert_eq!(log.state_for(2, 0.5, 0.0), 141); // norte -> z
        assert_eq!(log.state_for(5, 0.5, 0.0), 139); // este -> x
        assert_eq!(log.state_for(0, 0.5, 0.0), 140); // abajo -> y
    }

    #[test]
    fn slabs_follow_the_clicked_face_and_height() {
        let slab = placeable(342).unwrap(); // oak_slab
        assert_eq!(slab.state_for(1, 0.5, 0.0), 15180); // arriba -> abajo
        assert_eq!(slab.state_for(0, 0.5, 0.0), 15178); // abajo -> arriba
        assert_eq!(slab.state_for(2, 0.4, 0.0), 15180); // lado bajo -> abajo
        assert_eq!(slab.state_for(2, 0.6, 0.0), 15178); // lado alto -> arriba
    }

    #[test]
    fn stairs_face_the_player() {
        let stairs = placeable(15).unwrap(); // tuff_stairs
        assert_eq!(stairs.state_for(1, 0.5, 0.0), 26847); // mirando sur -> sur, abajo
        assert_eq!(stairs.state_for(1, 0.5, 180.0), 26827); // mirando norte -> norte, abajo
        assert_eq!(stairs.state_for(0, 0.5, 0.0), 26837); // cara de abajo -> arriba
    }

    #[test]
    fn torches_hang_on_the_wall_or_stand() {
        let torch = placeable(396).unwrap();
        assert_eq!(torch.state_for(1, 0.5, 0.0), 4926); // de pie
        assert_eq!(torch.state_for(2, 0.5, 0.0), 4927); // pared norte
        assert_eq!(torch.state_for(5, 0.5, 0.0), 4930); // pared este
        assert_eq!(torch.state_for(4, 0.5, 0.0), 4929); // pared oeste
        assert_eq!(torch.state_for(3, 0.5, 0.0), 4928); // pared sur
    }

    #[test]
    fn the_player_facing_and_half_helpers_match_vanilla() {
        assert_eq!(player_facing(0.0), 2); // sur
        assert_eq!(player_facing(180.0), 0); // norte
        assert_eq!(player_facing(90.0), 3); // oeste
        assert_eq!(player_facing(270.0), 1); // este
        assert_eq!(half_index(1, 0.5), 0);
        assert_eq!(half_index(0, 0.5), 1);
        assert_eq!(half_index(2, 0.6), 1);
        assert_eq!(half_index(2, 0.4), 0);
    }
}
