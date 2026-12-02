
impl TreeConfig {
    /// `TreeFeature.place`.
    pub fn place(&self, ctx: &mut Ctx<'_, '_>, origin: Pos) -> bool {
        let mut placed = Placed::default();
        if !self.do_place(ctx, origin, &mut placed)
            || (placed.trunks.is_empty() && placed.foliage.is_empty())
        {
            return false;
        }
        let mut logs: Vec<Pos> = placed.trunks.iter().copied().collect();
        let mut leaves: Vec<Pos> = placed.foliage.iter().copied().collect();
        logs.sort_by_key(|pos| (pos.1, pos.0, pos.2));
        leaves.sort_by_key(|pos| (pos.1, pos.0, pos.2));
        for decorator in &self.decorators {
            self.decorate(ctx, decorator, &logs, &leaves, &mut placed);
        }
        update_leaves(ctx, &placed);
        true
    }

    fn do_place(&self, ctx: &mut Ctx<'_, '_>, origin: Pos, placed: &mut Placed) -> bool {
        let tree_height = self.trunk_placer.base_height
            + ctx.random.next_int_bounded(self.trunk_placer.rand_a + 1)
            + ctx.random.next_int_bounded(self.trunk_placer.rand_b + 1);
        let foliage_height = self.foliage_height(ctx, tree_height);
        let trunk_height = tree_height - foliage_height;
        let leaf_radius = self.foliage_radius(ctx, trunk_height);
        let min_y = origin.1;
        let max_y = origin.1 + tree_height + 1;
        if min_y < ctx.region.min_y() + 1 || max_y > ctx.region.top_y() {
            return false;
        }
        let min_clipped = match self.minimum_size {
            FeatureSize::Two { min_clipped, .. } | FeatureSize::Three { min_clipped, .. } => {
                min_clipped
            }
        };
        let clipped = self.max_free_tree_height(ctx, tree_height, origin);
        if clipped < tree_height && !min_clipped.is_some_and(|min| clipped >= min) {
            return false;
        }
        let attachments = self.place_trunk(ctx, clipped, origin, placed);
        for attachment in attachments {
            self.create_foliage(ctx, attachment, foliage_height, leaf_radius, placed);
        }
        true
    }

    fn size_at_height(&self, tree_height: i32, y: i32) -> i32 {
        match self.minimum_size {
            FeatureSize::Two {
                limit,
                lower,
                upper,
                ..
            } => {
                if y < limit {
                    lower
                } else {
                    upper
                }
            }
            FeatureSize::Three {
                limit,
                upper_limit,
                lower,
                middle,
                upper,
                ..
            } => {
                if y < limit {
                    lower
                } else if y >= tree_height - upper_limit {
                    upper
                } else {
                    middle
                }
            }
        }
    }

    fn max_free_tree_height(&self, ctx: &Ctx<'_, '_>, max_height: i32, origin: Pos) -> i32 {
        for y in 0..=max_height + 1 {
            let r = self.size_at_height(max_height, y);
            for x in -r..=r {
                for z in -r..=r {
                    let pos = (origin.0 + x, origin.1 + y, origin.2 + z);
                    let vine = !self.ignore_vines
                        && ctx
                            .blocks
                            .is(ctx.get(pos.0, pos.1, pos.2), "minecraft:vine");
                    if !is_free(ctx, pos) || vine {
                        return y - 2;
                    }
                }
            }
        }
        max_height
    }

    // ---- tronco -----------------------------------------------------------

    fn place_below_trunk(&self, ctx: &mut Ctx<'_, '_>, pos: Pos, placed: &mut Placed) {
        if let Some(provider) = &self.below_trunk {
            if let Some(state) = provider.state(ctx, pos.0, pos.1, pos.2) {
                ctx.set(pos.0, pos.1, pos.2, state);
                placed.trunks.insert(pos);
            }
        }
    }

    fn place_log_axis(
        &self,
        ctx: &mut Ctx<'_, '_>,
        pos: Pos,
        axis: Option<&str>,
        placed: &mut Placed,
    ) -> bool {
        if !valid_tree_pos(ctx, pos) {
            return false;
        }
        let Some(mut state) = self.trunk.state(ctx, pos.0, pos.1, pos.2) else {
            return false;
        };
        if let Some(axis) = axis {
            state = ctx
                .blocks
                .with_property(state, "axis", axis)
                .unwrap_or(state);
        }
        ctx.set(pos.0, pos.1, pos.2, state);
        placed.trunks.insert(pos);
        true
    }

    fn place_log(&self, ctx: &mut Ctx<'_, '_>, pos: Pos, placed: &mut Placed) -> bool {
        self.place_log_axis(ctx, pos, None, placed)
    }

    fn place_log_if_free(&self, ctx: &mut Ctx<'_, '_>, pos: Pos, placed: &mut Placed) {
        if is_free(ctx, pos) {
            self.place_log(ctx, pos, placed);
        }
    }

    fn place_trunk(
        &self,
        ctx: &mut Ctx<'_, '_>,
        height: i32,
        origin: Pos,
        placed: &mut Placed,
    ) -> Vec<Attachment> {
        let below = (origin.0, origin.1 - 1, origin.2);
        match &self.trunk_placer.kind {
            TrunkKind::Straight => {
                self.place_below_trunk(ctx, below, placed);
                for y in 0..height {
                    self.place_log(ctx, (origin.0, origin.1 + y, origin.2), placed);
                }
                vec![Attachment::new(
                    (origin.0, origin.1 + height, origin.2),
                    0,
                    false,
                )]
            }
            TrunkKind::Forking => self.forking_trunk(ctx, height, origin, placed),
            TrunkKind::Giant => self.giant_trunk(ctx, height, origin, placed),
            TrunkKind::MegaJungle => {
                let mut attachments = self.giant_trunk(ctx, height, origin, placed);
                let mut branch = height - 2 - ctx.random.next_int_bounded(4);
                while branch > height / 2 {
                    let angle = ctx.random.next_float() * std::f32::consts::TAU;
                    let (mut bx, mut bz) = (0, 0);
                    for b in 0..5 {
                        bx = (1.5 + angle.cos() * b as f32) as i32;
                        bz = (1.5 + angle.sin() * b as f32) as i32;
                        self.place_log(
                            ctx,
                            (origin.0 + bx, origin.1 + branch - 3 + b / 2, origin.2 + bz),
                            placed,
                        );
                    }
                    attachments.push(Attachment::new(
                        (origin.0 + bx, origin.1 + branch, origin.2 + bz),
                        -2,
                        false,
                    ));
                    branch -= 2 + ctx.random.next_int_bounded(4);
                }
                attachments
            }
            TrunkKind::DarkOak => self.dark_oak_trunk(ctx, height, origin, placed),
            TrunkKind::Fancy => self.fancy_trunk(ctx, height, origin, placed),
            TrunkKind::Bending {
                min_height_for_leaves,
                bend_length,
            } => {
                let direction = HORIZONTAL[ctx.random.next_int_bounded(4) as usize];
                let log_height = height - 1;
                let mut pos = origin;
                self.place_below_trunk(ctx, below, placed);
                let mut points = Vec::new();
                for i in 0..=log_height {
                    if i + 1 >= log_height + ctx.random.next_int_bounded(2) {
                        pos = (pos.0 + direction.0, pos.1, pos.2 + direction.1);
                    }
                    if valid_tree_pos(ctx, pos) {
                        self.place_log(ctx, pos, placed);
                    }
                    if i >= *min_height_for_leaves {
                        points.push(Attachment::new(pos, 0, false));
                    }
                    pos.1 += 1;
                }
                let length = bend_length.sample(ctx.random);
                for _ in 0..=length {
                    if valid_tree_pos(ctx, pos) {
                        self.place_log(ctx, pos, placed);
                    }
                    points.push(Attachment::new(pos, 0, false));
                    pos = (pos.0 + direction.0, pos.1, pos.2 + direction.1);
                }
                points
            }
        }
    }

    fn forking_trunk(
        &self,
        ctx: &mut Ctx<'_, '_>,
        height: i32,
        origin: Pos,
        placed: &mut Placed,
    ) -> Vec<Attachment> {
        self.place_below_trunk(ctx, (origin.0, origin.1 - 1, origin.2), placed);
        let mut attachments = Vec::new();
        let lean = HORIZONTAL[ctx.random.next_int_bounded(4) as usize];
        let lean_height = height - ctx.random.next_int_bounded(4) - 1;
        let mut lean_steps = 3 - ctx.random.next_int_bounded(3);
        let (mut tx, mut tz) = (origin.0, origin.2);
        let mut top = None;
        for yo in 0..height {
            let yy = origin.1 + yo;
            if yo >= lean_height && lean_steps > 0 {
                tx += lean.0;
                tz += lean.1;
                lean_steps -= 1;
            }
            if self.place_log(ctx, (tx, yy, tz), placed) {
                top = Some(yy + 1);
            }
        }
        if let Some(y) = top {
            attachments.push(Attachment::new((tx, y, tz), 1, false));
        }
        let (mut tx, mut tz) = (origin.0, origin.2);
        let branch = HORIZONTAL[ctx.random.next_int_bounded(4) as usize];
        if branch != lean {
            let branch_pos = lean_height - ctx.random.next_int_bounded(2) - 1;
            let mut steps = 1 + ctx.random.next_int_bounded(3);
            let mut top = None;
            let mut yo = branch_pos;
            while yo < height && steps > 0 {
                if yo >= 1 {
                    let yy = origin.1 + yo;
                    tx += branch.0;
                    tz += branch.1;
                    if self.place_log(ctx, (tx, yy, tz), placed) {
                        top = Some(yy + 1);
                    }
                }
                yo += 1;
                steps -= 1;
            }
            if let Some(y) = top {
                attachments.push(Attachment::new((tx, y, tz), 0, false));
            }
        }
        attachments
    }

    fn giant_trunk(
        &self,
        ctx: &mut Ctx<'_, '_>,
        height: i32,
        origin: Pos,
        placed: &mut Placed,
    ) -> Vec<Attachment> {
        let below = (origin.0, origin.1 - 1, origin.2);
        for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            self.place_below_trunk(ctx, (below.0 + dx, below.1, below.2 + dz), placed);
        }
        for hh in 0..height {
            self.place_log_if_free(ctx, (origin.0, origin.1 + hh, origin.2), placed);
            if hh < height - 1 {
                self.place_log_if_free(ctx, (origin.0 + 1, origin.1 + hh, origin.2), placed);
                self.place_log_if_free(ctx, (origin.0 + 1, origin.1 + hh, origin.2 + 1), placed);
                self.place_log_if_free(ctx, (origin.0, origin.1 + hh, origin.2 + 1), placed);
            }
        }
        vec![Attachment::new(
            (origin.0, origin.1 + height, origin.2),
            0,
            true,
        )]
    }

    fn dark_oak_trunk(
        &self,
        ctx: &mut Ctx<'_, '_>,
        height: i32,
        origin: Pos,
        placed: &mut Placed,
    ) -> Vec<Attachment> {
        let below = (origin.0, origin.1 - 1, origin.2);
        for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            self.place_below_trunk(ctx, (below.0 + dx, below.1, below.2 + dz), placed);
        }
        let lean = HORIZONTAL[ctx.random.next_int_bounded(4) as usize];
        let lean_height = height - ctx.random.next_int_bounded(4);
        let mut lean_steps = 2 - ctx.random.next_int_bounded(3);
        let (x, y, z) = origin;
        let (mut tx, mut tz) = (x, z);
        let ey = y + height - 1;
        for dy in 0..height {
            if dy >= lean_height && lean_steps > 0 {
                tx += lean.0;
                tz += lean.1;
                lean_steps -= 1;
            }
            let pos = (tx, y + dy, tz);
            if is_air_or_leaves(ctx, pos) {
                for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    self.place_log(ctx, (pos.0 + dx, pos.1, pos.2 + dz), placed);
                }
            }
        }
        let mut attachments = vec![Attachment::new((tx, ey, tz), 0, true)];
        for ox in -1..=2 {
            for oz in -1..=2 {
                if (!(0..=1).contains(&ox) || !(0..=1).contains(&oz))
                    && ctx.random.next_int_bounded(3) == 0
                {
                    let length = ctx.random.next_int_bounded(3) + 2;
                    for branch_y in 0..length {
                        self.place_log(ctx, (x + ox, ey - branch_y - 1, z + oz), placed);
                    }
                    attachments.push(Attachment::new((x + ox, ey, z + oz), 0, false));
                }
            }
        }
        attachments
    }
}
